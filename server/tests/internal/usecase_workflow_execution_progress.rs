use crate::usecase_workflow_execution_progress_test_helpers::command_gate;
use crate::usecase_workflow_execution_progress_test_helpers::tree_status;
use releashd::test_support::integration::platform::FailureRecordStore;
use releashd::test_support::integration::sessions::AgentSessionRepository;
use releashd::test_support::integration::workflow::ApprovalCommand;
use releashd::test_support::integration::workflow::ExecutionTreeArchiveRepository;
use releashd::test_support::integration::workflow::RetryNodeCommand;
use releashd::test_support::integration::workflow::{
    RecordingWorkflowAgentSessions, EFFECT_AGENT_SESSION_ID,
};

use crate::usecase_workflow_execution_progress::workflow_host_tests::AcceptingWorktreeResolver;
use crate::usecase_workflow_execution_progress_test_helpers::archive_fixture;
use crate::usecase_workflow_execution_progress_test_helpers::archive_workflow;
use crate::usecase_workflow_execution_progress_test_helpers::TestSessions;
use crate::usecase_workflow_execution_progress_test_helpers::TestWorktrees;
use releashd::test_support::integration::persistence::archive_removed_execution_trees;
use releashd::test_support::integration::persistence::build_startup_gc_request;
use releashd::test_support::integration::persistence::LiveWorktreeResolution;
use releashd::test_support::integration::persistence::LiveWorktreeSet;
use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::persistence::StdGcFileSystem;
use releashd::test_support::integration::persistence::StoreLayout;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::providers::{
    ProviderExecutionTreeStopCommand, ProviderExecutionTreeStopTransaction,
};
use releashd::test_support::integration::sessions::AgentSession;
use releashd::test_support::integration::sessions::AgentSessionTreeLocation;
use releashd::test_support::integration::sessions::LocalAgentSessionRepository;
use releashd::test_support::integration::workflow::current_timestamp;
use releashd::test_support::integration::workflow::workflow_execution_ExecutionTree;
use releashd::test_support::integration::workflow::ExecutionStatus;
use releashd::test_support::integration::workflow::ExecutionTreeLaunch;
use releashd::test_support::integration::workflow::NodeExecutionFailureKind;
use releashd::test_support::integration::workflow::NodeExecutionStatus;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::NodeKindName;
use releashd::test_support::integration::workflow::NodeStart;
use releashd::test_support::integration::workflow::RuntimeExecutionState;
use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;
use releashd::test_support::integration::workflow::SubmitOutputCommand;
use releashd::test_support::integration::workflow::TestActivationGate;
use releashd::test_support::integration::workflow::WorkflowError;
use releashd::test_support::integration::workflow::{CommandExit, CommandOutput, TestCommand};
use releashd::test_support::integration::workspace::SqliteWorkspaceTreeRepository;
use releashd::test_support::integration::workspace::WorkspaceIdentity;
use std::sync::Arc;

use releashd::test_support::integration::workflow as facts;

async fn stored_meta(store: &Arc<LocalEventStore>, tree: &str, node: &str) -> facts::NodeFactMeta {
    facts::read_tree_records(store, tree)
        .await
        .unwrap()
        .into_iter()
        .find(|record| record.meta.node_execution_id.as_str() == node)
        .unwrap()
        .meta
}

fn stopped() -> NodeFact {
    NodeFact::StopReceived(facts::StopReceivedFact {
        activity_after_stop: Default::default(),
        result_summary: None,
        token_usage: None,
    })
}

fn attached(id: &str) -> NodeFact {
    NodeFact::SessionAttached(facts::SessionAttachedFact {
        session_id: id.into(),
        transcript_ref: None,
        provider_session_id: None,
        initial_instruction_admitted: false,
    })
}

fn command_spawned(display_command: String) -> NodeFact {
    NodeFact::CommandSpawned(facts::CommandSpawnedFact {
        display_command,
        shell: None,
        cwd: None,
    })
}

#[tokio::test]
pub async fn test_実行木読取_load_execution_revisionで失敗分類を保持する() {
    use releashd::test_support::integration::persistence::ReadFailure;
    use releashd::test_support::integration::transport::classified_error;
    // Given
    let fixture = archive_fixture();
    for (failure, expected) in ReadFailure::cases() {
        fixture.store.fail_next_read(failure);
        // When
        let error = fixture
            .host
            .progress
            .test_load_execution_at("00000000-0000-4000-8000-000000000001")
            .await
            .unwrap_err();
        // Then
        assert!(matches!(
            &error,
            WorkflowError::Technical(
                releashd::test_support::integration::workflow::WorkflowTechnicalFailure::Store(_)
            )
        ));
        assert_eq!(classified_error(error).code, expected);
    }
}

#[tokio::test]
pub async fn test_実行木archive_状態確認後の自然完了で再登録できなくても終了状態を保って隠す() {
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap();
    let meta = &records[0].meta;
    let commit_lock = fixture.host.progress.test_commit_lock(&id).await;
    let commit_guard = commit_lock.lock().await;
    let mut archive = Box::pin(fixture.runtime.archive_execution_tree(&id));
    assert!(futures_util::poll!(archive.as_mut()).is_pending());
    // When
    for kind in ["submit_received", "stop_received"] {
        releashd::test_support::integration::workflow::append_single_fact(
            &fixture.store,
            meta,
            &releashd::test_support::integration::workflow::decode(kind, "{}").unwrap(),
            2000,
        )
        .await
        .unwrap();
    }
    drop(commit_guard);
    archive.await.unwrap();
    // Then
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Completed
    );
    assert_eq!(
        fixture
            .repository
            .archive_snapshot_for(std::slice::from_ref(&id))
            .await
            .unwrap()
            .records
            .len(),
        1
    );
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_起動時recovery_gcのarchiveと直列化しarchive後に実行木もプロセスも復元しない() {
    use releashd::test_support::integration::persistence::ExecutionTreeGc;
    use releashd::test_support::integration::workflow::NodeFactMeta;
    use releashd::test_support::integration::workflow::StartedFact;
    use releashd::test_support::integration::workflow::TreeRootFact;

    for (launched_as, kind, node) in [
        (
            ExecutionTreeLaunch::Workflow,
            NodeKindName::Command,
            "command: {run: 'must-not-start'}",
        ),
        (
            ExecutionTreeLaunch::Session,
            NodeKindName::Session,
            "session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}",
        ),
    ] {
        // Given
        let fixture = archive_fixture();
        let id = "00000000-0000-4000-8000-000000000997";
        let definition = releashd::test_support::integration::workflow::parse_workflow_yaml(
            &format!("name: recovery\ndescription: test\nnodes:\n  main: {{{node}}}"),
        )
        .unwrap();
        let definition = definition.load(&mut facts::new_definition_id).unwrap();
        let fact = NodeFact::Started(StartedFact {
            definition_id: definition.entry().clone(),
            inheritance: Default::default(),
            parent: None,
            root: Some(Box::new(TreeRootFact {
                repository_root: Some("/repo".into()),
                workspace_identity: "/missing/worktree".into(),
                worktree_path: "/missing/worktree".into(),
                request: String::new(),
                workflow_name: definition.name().to_owned(),
                definition: Some(definition),
                launched_as,
            })),
        });
        releashd::test_support::integration::workflow::append_fact_batch_for_seed(
            &fixture.store,
            &[(
                NodeFactMeta {
                    tree_id: id.into(),
                    node_execution_id:
                        releashd::test_support::integration::workflow::NodeExecutionId::new(
                            id.into(),
                        )
                        .unwrap(),
                    parent_id: None,
                    node_name: "main".into(),
                    kind,
                    attempt: 1,
                },
                fact,
            )],
            1,
            id,
        )
        .unwrap();
        let activation_gate = fixture.host.progress.test_activation_gate(id).await;
        let activation_guard = activation_gate.test_lock().lock().await;
        let mut recovery = Box::pin(
            crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(
                &fixture.host,
                &fixture.app,
            ),
        );
        assert!(futures_util::poll!(recovery.as_mut()).is_pending());

        // When
        let mut archive = Box::pin(fixture.runtime.archive_removed_tree(id));
        assert!(futures_util::poll!(archive.as_mut()).is_pending());
        assert!(fixture
            .repository
            .archive_snapshot_for(&[id.into()])
            .await
            .unwrap()
            .records
            .is_empty());
        let mut operations = Box::pin(async { tokio::join!(recovery, archive) });
        crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
            operations.as_mut(),
            || Arc::strong_count(&activation_gate) >= 3,
        )
        .await;
        drop(activation_guard);
        let (recovered, archived) =
            tokio::time::timeout(std::time::Duration::from_secs(5), operations)
                .await
                .expect("timed out waiting for recovery and archive after releasing activation gate");
        recovered.unwrap();
        archived.unwrap();
        crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(
            &fixture.host,
            &fixture.app,
        )
        .await
        .unwrap();

        // Then
        assert_eq!(
            tree_status(&fixture.store, id).await,
            ExecutionStatus::Running
        );
        assert!(fixture.sessions.prepared.lock().unwrap().is_empty());
        assert!(fixture.sessions.activated.lock().unwrap().is_empty());
        assert!(fixture.sessions.recovered.lock().unwrap().is_empty());
        assert!(fixture
            .host
            .node_processes
            .test_active_commands()
            .lock()
            .unwrap()
            .is_empty());
        let facts =
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, id)
                .await
                .unwrap();
        assert!(!facts.iter().any(|record| matches!(
            record.fact,
            NodeFact::CommandSpawned(_) | NodeFact::SessionAttached(_)
        )));
    }
}

#[tokio::test]
pub async fn test_起動時recovery_起動済みの実行木のプロセスを再起動しない() {
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    let before =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap();
    // When
    crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(
        &fixture.host,
        &fixture.app,
    )
    .await
    .unwrap();
    // Then
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap(),
        before
    );
}

#[tokio::test]
pub async fn test_起動時recovery_通常起動と同じsessionを一度だけ起動する() {
    // Given
    let fixture = archive_fixture();
    let startup = releashd::test_support::integration::workflow::WorkflowStartupUsecase::new(
        Arc::new(
            releashd::test_support::integration::workflow::StoredWorkflowStartupRepository(
                fixture.store.clone(),
            ),
        ),
        fixture.host.progress.clone(),
    );
    let retrying = releashd::test_support::integration::platform::test_retrying();
    let mut gates = fixture.host.progress.test_activation_gates().lock().await;
    let mut start = Box::pin(archive_workflow(&fixture));
    assert!(futures_util::poll!(start.as_mut()).is_pending());
    let id = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            _ = start.as_mut() => panic!("start must wait for activation gate"),
            id = async {
                loop {
                    let ids = releashd::test_support::integration::workflow::list_tree_ids(
                        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(fixture.store.clone()), None,
                    ).await.unwrap();
                    if let Some(id) = ids.into_iter().next() { break id; }
                    tokio::task::yield_now().await;
                }
            } => id,
        }
    })
    .await
    .expect("timed out waiting for a persisted tree before activation, no tree ID observed");
    let gate = Arc::new(TestActivationGate::new());
    let guard = gate.test_lock().lock().await;
    gates.insert(id.clone(), Arc::downgrade(&gate));
    drop(gates);
    crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
        start.as_mut(),
        || Arc::strong_count(&gate) > 1,
    )
    .await;
    let mut recovery = Box::pin(releashd::test_support::integration::platform::recover(
        &retrying, &startup,
    ));
    assert!(futures_util::poll!(recovery.as_mut()).is_pending());

    // When
    drop(guard);
    let (started, recovered) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(start, recovery)
    })
    .await
    .expect("timed out waiting for start and recovery after gate release, join pending");
    assert_eq!(started, id);
    recovered.unwrap();

    // Then
    assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 1);
    assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 1);
    assert_eq!(fixture.sessions.live_sessions.lock().unwrap().len(), 1);
    assert!(fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap()
        .is_active());
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap();
    assert_eq!(
        records
            .iter()
            .filter(|record| matches!(record.fact, NodeFact::SessionAttached(_)))
            .count(),
        1
    );
    assert!(!records
        .iter()
        .any(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
}

#[tokio::test]
pub async fn test_起動時recovery_回復が先に起動したsessionへの古い起動要求を無視する() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started(
            "  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}",
            "/repo",
        )
        .await;
    let execution = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap();
    let leaf = execution
        .leaf_start_for(&execution.node_executions[0].id)
        .unwrap();
    fixture
        .sessions
        .block_preparation
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mut recovery = Box::pin(
        crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(
            &fixture.host,
            &fixture.app,
        ),
    );
    assert!(futures_util::poll!(recovery.as_mut()).is_pending());
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            _ = fixture.sessions.preparation_entered.notified() => {},
            _ = recovery.as_mut() => panic!("recovery must wait for preparation"),
        }
    })
    .await
    .expect(
        "timed out waiting for session preparation, no entry notification and recovery pending",
    );

    // When
    let mut start = Box::pin(fixture.host.progress.test_start_nodes(
        &snapshot.id,
        "/repo",
        vec![NodeStart::Leaf(leaf)],
    ));
    assert!(futures_util::poll!(start.as_mut()).is_pending());
    fixture.sessions.preparation_release.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(5), recovery)
        .await
        .expect("timed out waiting for recovery, still pending after preparation release")
        .unwrap();
    let before = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), start)
        .await
        .expect("timed out waiting for start, still pending after recovery")
        .unwrap();

    // Then
    assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 1);
    assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 1);
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id
        )
        .await
        .unwrap(),
        before
    );
}

#[tokio::test]
pub async fn test_workflow起動_構築時に渡した保存先のpromptをsessionへ渡す() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let workflows_dir = fixture._directory.path().join("workflows");
    std::fs::create_dir_all(workflows_dir.join("instructions")).unwrap();
    std::fs::write(
        workflows_dir.join("instructions/isolated-host.md"),
        "isolated host instruction",
    )
    .unwrap();
    let workflow = releashd::test_support::integration::workflow::parse_workflow_yaml(
        "description: test\nnodes:\n  main: {session: {provider: codex, prompts: {user: [instructions/isolated-host.md]}}}",
    )
    .unwrap();

    // When
    fixture
        .host
        .start(workflow, "/repo".into(), None)
        .await
        .unwrap();

    // Then
    let instructions = fixture.sessions.initial_instructions.lock().unwrap();
    assert_eq!(instructions.len(), 1);
    assert_eq!(
        instructions[0]
            .split_once("\n\n## 完了時の必須アクション")
            .unwrap()
            .0,
        "isolated host instruction"
    );
}

#[tokio::test]
pub async fn test_workflow永続化_本番構成で起動と完了の記録から状態を復元する() {
    {
        let status = ExecutionStatus::Completed;
        // Given
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
            store.clone(),
        ));
        let query =
            releashd::test_support::integration::workspace::SqliteWorkspaceQueryService::new(
                store.clone(),
            );
        let host = Arc::new(
            crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(),
                app.clone(),
                Arc::new(TestSessions::default()),
                Arc::new(TestWorktrees::default()),
                Arc::new(AcceptingWorktreeResolver),
                Arc::new(
                    releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(
                        directory.path().into(),
                        None,
                    ),
                ),
            ),
        );
        let workflow = releashd::test_support::integration::workflow::parse_workflow_yaml(
            "name: persistence\ndescription: test\nnodes:\n  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}",
        ).unwrap();

        // When
        let execution_id = host
            .start(workflow, &directory.path().to_string_lossy(), None)
            .await
            .unwrap();
        let snapshot = host
            .progress
            .test_load_execution(&execution_id)
            .await
            .unwrap();

        // Then
        assert_eq!(*snapshot.state(), RuntimeExecutionState::Running);
        assert!(!directory.path().join("workflow_executions").exists());

        // When
        {
            let node = &snapshot.node_executions[0];
            let control = host.control_plane.clone();
            host.runtime
                .submit_output(SubmitOutputCommand {
                    node_execution_id: node.id.to_string(),
                    artifact: None,
                })
                .await
                .unwrap();
            let recorded = control
                .record_provider_stop(
                    ProviderExecutionTreeStopCommand {
                        conversation_after_stop:
                            releashd::test_support::integration::sessions::conversation_after_stop(
                                snapshot.connected_session(&node.id).unwrap(),
                            ),
                        tree_id: execution_id.clone(),
                        node_execution_id: node.id.to_string(),
                        binding_id: "binding-persistence-test".into(),
                    },
                    &[],
                )
                .await
                .unwrap();
            control.advance_after_provider_stop(recorded).await.unwrap();
        }

        // Then
        let record = releashd::test_support::integration::workspace::WorkspaceQueryService::execution_summaries(
            query.as_ref(),
            None,
            None,
        )
        .await
        .unwrap()
        .into_iter()
        .find(|execution| execution.execution_id == execution_id)
        .unwrap();
        assert_eq!(record.status, status);
        let reloaded = releashd::test_support::integration::workspace::WorkspaceQueryService::execution_summaries(
            query.as_ref(),
            None,
            None,
        )
        .await
        .unwrap()
        .into_iter()
        .find(|execution| execution.execution_id == execution_id)
        .unwrap();
        assert_eq!(reloaded, record);
        assert!(!directory.path().join("workflow_executions").exists());
    }
}

#[tokio::test]
pub async fn test_実行木archive_gcはrepository_rootのない旧実行木も所属repo単位で判定する() {
    use releashd::test_support::integration::persistence::archive_removed_execution_trees;
    use releashd::test_support::integration::persistence::LiveWorktreeResolution;
    use releashd::test_support::integration::persistence::LiveWorktreeSet;
    use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;
    // Given
    let fixture = archive_fixture();
    let id = "agent-session-00000000000040008000000000000099";
    let facts = SessionExecutionTreeRootFacts::new(
        id,
        releashd::test_support::integration::workflow::new_definition_id(),
        "/repos/a-worktrees/feature",
        "/repos/a-worktrees/feature",
        releashd::test_support::integration::providers::ProviderKind::Codex,
        None,
    )
    .unwrap();
    releashd::test_support::integration::workflow::append_fact_batch_for_seed(
        &fixture.store,
        &facts.into_facts(),
        1,
        "legacy-root",
    )
    .unwrap();
    assert_eq!(
        fixture
            .repository
            .location(id)
            .await
            .unwrap()
            .repository_root,
        None
    );
    fixture
        .sessions
        .live_sessions
        .lock()
        .unwrap()
        .insert(id.into());
    let resolution = |unreadable: &str| {
        LiveWorktreeResolution::new(LiveWorktreeSet::default(), vec![unreadable.into()])
            .with_repository_paths(vec!["/repos/a".into(), "/repos/b".into()])
    };
    // When / Then
    assert!(
        archive_removed_execution_trees(Some(&resolution("/repos/a")), &fixture.runtime)
            .await
            .stopped
            .is_none()
    );
    assert!(fixture
        .repository
        .archive_snapshot_for(&[id.into()])
        .await
        .unwrap()
        .records
        .is_empty());
    assert_eq!(
        tree_status(&fixture.store, id).await,
        ExecutionStatus::Running
    );
    assert!(
        archive_removed_execution_trees(Some(&resolution("/repos/b")), &fixture.runtime)
            .await
            .stopped
            .is_none()
    );
    assert_eq!(
        tree_status(&fixture.store, id).await,
        ExecutionStatus::Running
    );
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_実行木archive_workflowのsessionを止め一覧から隠す() {
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    assert!(!fixture.sessions.live_sessions.lock().unwrap().is_empty());
    // When
    fixture.runtime.archive_execution_tree(&id).await.unwrap();
    // Then
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Running
    );
    assert_eq!(fixture.visible_root_count("/missing/worktree").await, 0);
    let facts =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap();
    assert!(facts
        .iter()
        .any(|record| matches!(record.fact, NodeFact::ArchiveRequested(_))));
    let next = archive_workflow(&fixture).await;
    assert_ne!(id, next);
}

#[tokio::test]
pub async fn test_実行木archive_provider_idのない単独sessionも同じ操作を使う() {
    // Given
    let fixture = archive_fixture();
    let id = "agent-session-00000000000040008000000000000012";
    let facts = SessionExecutionTreeRootFacts::new(
        id,
        releashd::test_support::integration::workflow::new_definition_id(),
        "/missing/worktree",
        "/missing/worktree",
        releashd::test_support::integration::providers::ProviderKind::Codex,
        None,
    )
    .unwrap();
    releashd::test_support::integration::workflow::append_fact_batch_for_seed(
        &fixture.store,
        &facts.into_facts(),
        1,
        "archive-standalone",
    )
    .unwrap();
    fixture
        .sessions
        .live_sessions
        .lock()
        .unwrap()
        .insert(id.into());
    assert_eq!(fixture.visible_root_count("/missing/worktree").await, 1);
    // When
    fixture.runtime.archive_execution_tree(id).await.unwrap();
    // Then
    assert_eq!(fixture.visible_root_count("/missing/worktree").await, 0);
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
    assert_eq!(
        tree_status(&fixture.store, id).await,
        ExecutionStatus::Running
    );
    assert_eq!(
        fixture
            .repository
            .archive_snapshot_for(&[id.into()])
            .await
            .unwrap()
            .records
            .len(),
        1
    );
}

#[tokio::test]
pub async fn test_実行木archive_書込失敗ではarchiveを記録しない() {
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    fixture.store.close_write_queue_for_tests();
    // When
    assert!(tokio::time::timeout(
        std::time::Duration::from_secs(5),
        fixture.runtime.archive_execution_tree(&id)
    )
    .await
    .expect("timed out waiting for archive with closed write queue, operation pending")
    .is_err());
    // Then
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Running
    );
    assert!(fixture
        .repository
        .archive_snapshot_for(&[id])
        .await
        .unwrap()
        .records
        .is_empty());
}

#[tokio::test]
pub async fn test_実行木archive_gcはgit登録の消失だけで判定する() {
    use releashd::test_support::integration::persistence::LiveWorktree;

    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    assert_eq!(
        fixture
            .repository
            .location(&id)
            .await
            .unwrap()
            .repository_root
            .as_deref(),
        Some("/repo")
    );
    let live = LiveWorktreeResolution::new(
        LiveWorktreeSet::from_worktrees([LiveWorktree {
            path: "/missing/worktree".into(),
            workspace_state_keys: Vec::new(),
            review_comment_keys: Vec::new(),
        }]),
        Vec::new(),
    );
    // When / Then: directory is absent but Git registration is authoritative.
    assert!(
        archive_removed_execution_trees(Some(&live), &fixture.runtime)
            .await
            .stopped
            .is_none()
    );
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Running
    );
    let unknown = LiveWorktreeResolution::new(LiveWorktreeSet::default(), vec!["/repo".into()]);
    assert!(
        archive_removed_execution_trees(Some(&unknown), &fixture.runtime)
            .await
            .stopped
            .is_none()
    );
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Running
    );
    let removed = LiveWorktreeResolution::new(
        LiveWorktreeSet::default(),
        vec!["/unrelated-unreadable-repo".into()],
    );
    assert!(
        archive_removed_execution_trees(Some(&removed), &fixture.runtime)
            .await
            .stopped
            .is_none()
    );
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Running
    );
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_実行木archive_停止失敗でもarchiveを保持し再実行で停止する() {
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    fixture
        .sessions
        .stop_fails
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // When / Then
    assert!(fixture.runtime.archive_execution_tree(&id).await.is_err());
    assert_eq!(
        fixture
            .repository
            .archive_snapshot_for(std::slice::from_ref(&id))
            .await
            .unwrap()
            .records
            .len(),
        1
    );
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Running
    );
    fixture
        .sessions
        .stop_fails
        .store(false, std::sync::atomic::Ordering::SeqCst);
    fixture.runtime.archive_execution_tree(&id).await.unwrap();
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
    assert_eq!(
        fixture
            .repository
            .archive_snapshot_for(&[id])
            .await
            .unwrap()
            .records
            .len(),
        1
    );
}

#[tokio::test]
pub async fn test_実行木archive_終了済みは状態を保持しrestoreでも再開しない() {
    // Given
    {
        let status = ExecutionStatus::Completed;
        let fixture = archive_fixture();
        let id = archive_workflow(&fixture).await;
        {
            let state = fixture
                .host
                .progress
                .test_load_execution(&id)
                .await
                .unwrap();
            let node = &state.node_executions[0];
            fixture
                .runtime
                .submit_output(SubmitOutputCommand {
                    node_execution_id: node.id.to_string(),
                    artifact: None,
                })
                .await
                .unwrap();
            let commit = fixture
                .runtime
                .commit_provider_stop(
                    ProviderExecutionTreeStopCommand {
                        conversation_after_stop:
                            releashd::test_support::integration::sessions::conversation_after_stop(
                                state.connected_session(&node.id).unwrap(),
                            ),
                        tree_id: id.clone(),
                        node_execution_id: node.id.to_string(),
                        binding_id: "archive-complete".into(),
                    },
                    Vec::new(),
                )
                .await
                .unwrap();
            commit.follow_up.await.unwrap();
        }
        fixture.runtime.archive_execution_tree(&id).await.unwrap();
        fixture.runtime.restore_execution_tree(&id).await.unwrap();
        // When / Then
        assert_eq!(tree_status(&fixture.store, &id).await, status);
        assert!(fixture
            .repository
            .archive_snapshot_for(std::slice::from_ref(&id))
            .await
            .unwrap()
            .records
            .is_empty());
        assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
    }
}

#[tokio::test]
pub async fn test_実行木archive_command停止を待つ間もarchiveの記録を保持する() {
    // Given

    let fixture = archive_fixture();
    let id = "00000000-0000-4000-8000-000000000013";
    let mut facts = SessionExecutionTreeRootFacts::new(
        id,
        releashd::test_support::integration::workflow::new_definition_id(),
        "/missing/worktree",
        "/missing/worktree",
        releashd::test_support::integration::providers::ProviderKind::Codex,
        None,
    )
    .unwrap();
    facts.meta.kind = NodeKindName::Command;
    let NodeFact::Started(started) = &mut facts.started else {
        unreachable!()
    };
    let root = started.root.as_mut().unwrap();
    root.launched_as = releashd::test_support::integration::workflow::ExecutionTreeLaunch::Workflow;
    let definition_id = started.definition_id.clone();
    root.definition = Some(
        facts::parse_workflow_yaml(
            "name: command-stop\ndescription: test\nnodes:\n  main: {command: {run: unused}}",
        )
        .unwrap()
        .load(&mut || definition_id.clone())
        .unwrap(),
    );
    root.workflow_name = "command-stop".into();
    releashd::test_support::integration::workflow::append_fact_batch_for_seed(
        &fixture.store,
        &[(facts.meta, facts.started)],
        1,
        "seed-command",
    )
    .unwrap();
    fixture
        .host
        .progress
        .test_active_command_executions()
        .lock()
        .await
        .insert(facts::NodeExecutionId::new(id.into()).unwrap(), id.into());
    fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .insert(
            releashd::test_support::integration::workflow::NodeExecutionId::new(id.into()).unwrap(),
            releashd::test_support::integration::process::ActiveCommandHandle::for_test(),
        );
    let (stopped, completion) = tokio::sync::oneshot::channel::<()>();
    fixture
        .host
        .progress
        .test_command_completion_observers()
        .lock()
        .await
        .insert(
            facts::NodeExecutionId::new(id.into()).unwrap(),
            tokio::spawn(async move {
                completion.await.unwrap();
            }),
        );
    let archive = fixture.runtime.archive_worktree("/missing/worktree/");
    tokio::pin!(archive);
    crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
        archive.as_mut(),
        || {
            fixture
                .host
                .node_processes
                .test_active_commands()
                .lock()
                .unwrap()
                .is_empty()
        },
    )
    .await;
    // When / Then
    assert_eq!(
        fixture
            .repository
            .archive_snapshot_for(&[id.into()])
            .await
            .unwrap()
            .records
            .len(),
        1
    );
    stopped.send(()).unwrap();
    archive.await.unwrap();
}

#[tokio::test]
pub async fn test_実行木archive_gcは単独sessionの所属repoだけの読取結果で判定する() {
    use releashd::test_support::integration::persistence::build_startup_gc_request;
    use releashd::test_support::integration::persistence::StdGcFileSystem;
    use releashd::test_support::integration::providers::ProviderKind;
    use releashd::test_support::integration::sessions::AgentSession;
    use releashd::test_support::integration::sessions::AgentSessionRepository;
    use releashd::test_support::integration::sessions::AgentSessionTreeLocation;
    use releashd::test_support::integration::sessions::LocalAgentSessionRepository;

    use releashd::test_support::integration::workspace::WorkspaceIdentity;

    for folder_remains in [true, false] {
        // Given
        let fixture = archive_fixture();
        let (repo_dir, repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&repo);
        let worktree_path = fixture
            .directory
            .path()
            .canonicalize()
            .unwrap()
            .join("worktree");
        let worktree = repo.worktree("feature", &worktree_path, None).unwrap();
        let path = worktree_path.to_str().unwrap();
        let id = "agent-session-00000000000040008000000000000034";
        LocalAgentSessionRepository::new(fixture.store.clone())
            .create(
                AgentSession::create(
                    id,
                    WorkspaceIdentity::new(path),
                    path,
                    ProviderKind::Codex,
                    Default::default(),
                    AgentSessionTreeLocation::session_tree_root(id).unwrap(),
                )
                .unwrap(),
                "create-session-gc",
            )
            .await
            .unwrap();
        fixture
            .sessions
            .live_sessions
            .lock()
            .unwrap()
            .insert(id.into());
        let root = repo_dir.path().canonicalize().unwrap();
        assert_eq!(
            fixture
                .repository
                .location(id)
                .await
                .unwrap()
                .repository_root
                .as_deref(),
            root.to_str()
        );
        let repos = Arc::new(parking_lot::RwLock::new(vec![
            root.to_string_lossy().into_owned(),
            fixture
                .directory
                .path()
                .join("unreadable-repo")
                .to_string_lossy()
                .into_owned(),
        ]));
        if !folder_remains {
            std::fs::remove_dir_all(&worktree_path).unwrap();
        }
        let resolution = || {
            build_startup_gc_request(
                fixture.directory.path().into(),
                repos.clone(),
                &StdGcFileSystem::default(),
            )
            .live_worktrees
        };

        // When / Then: Git registration protects the tree even without its folder.
        assert!(
            archive_removed_execution_trees(resolution().as_ref(), &fixture.runtime)
                .await
                .stopped
                .is_none()
        );
        assert_eq!(
            tree_status(&fixture.store, id).await,
            ExecutionStatus::Running
        );
        let mut options = git2::WorktreePruneOptions::new();
        options.valid(true).working_tree(false);
        worktree.prune(Some(&mut options)).unwrap();
        let git_dir = repo.path().to_path_buf();
        let hidden_git = root.join("hidden-git");
        std::fs::rename(&git_dir, &hidden_git).unwrap();
        assert!(
            archive_removed_execution_trees(resolution().as_ref(), &fixture.runtime)
                .await
                .stopped
                .is_none()
        );
        assert_eq!(
            tree_status(&fixture.store, id).await,
            ExecutionStatus::Running
        );
        assert!(fixture
            .repository
            .archive_snapshot_for(&[id.into()])
            .await
            .unwrap()
            .records
            .is_empty());
        std::fs::rename(&hidden_git, &git_dir).unwrap();

        // When
        assert!(
            archive_removed_execution_trees(resolution().as_ref(), &fixture.runtime)
                .await
                .stopped
                .is_none()
        );

        // Then
        assert_eq!(
            tree_status(&fixture.store, id).await,
            ExecutionStatus::Running
        );
        assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
        assert_eq!(worktree_path.exists(), folder_remains);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
pub async fn test_実行木restore_同じarchive期間への並行要求は一度だけ記録する() {
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    for period in 1..=2 {
        fixture.runtime.archive_execution_tree(&id).await.unwrap();
        let barrier = Arc::new(tokio::sync::Barrier::new(8));
        let mut tasks = Vec::new();
        // When
        for _ in 0..8 {
            let runtime = fixture.runtime.clone();
            let id = id.clone();
            let barrier = barrier.clone();
            tasks.push(tokio::spawn(async move {
                barrier.wait().await;
                runtime.restore_execution_tree(&id).await
            }));
        }
        for task in tasks {
            task.await.unwrap().unwrap();
        }
        // Then
        let records =
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
                .await
                .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(
                    record.fact,
                    releashd::test_support::integration::workflow::NodeFact::RestoreRequested
                ))
                .count(),
            period
        );
        assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
    }
}

#[tokio::test]
pub async fn test_worktree削除中_外部変更を拒否して読み取りと内部archiveを許可する() {
    use releashd::test_support::integration::platform::WorktreeExecutionArchiver;
    use releashd::test_support::integration::workflow::ApprovalCommand;
    use releashd::test_support::integration::workflow::ResumeSessionCommand;
    use releashd::test_support::integration::workflow::RetryNodeCommand;
    use releashd::test_support::integration::workflow::StartExecutionCommand;
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    let node = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap()
        .node_executions[0]
        .id
        .clone();
    let _deletion = fixture
        .runtime
        .begin_worktree_deletion("/missing/worktree/")
        .await
        .unwrap();
    let before =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap();
    // When
    let errors = [
        fixture
            .runtime
            .archive_execution_tree(&id)
            .await
            .unwrap_err(),
        fixture
            .runtime
            .restore_execution_tree(&id)
            .await
            .unwrap_err(),
        fixture
            .runtime
            .retry_node(RetryNodeCommand {
                execution_id: id.clone(),
                node_execution_id: node.to_string(),
            })
            .await
            .unwrap_err(),
        fixture
            .runtime
            .resume_session(ResumeSessionCommand {
                execution_id: id.clone(),
                session_id: node.to_string(),
            })
            .await
            .unwrap_err(),
        fixture
            .runtime
            .resolve_approval(ApprovalCommand {
                execution_id: id.clone(),
                node_name: "main".into(),
                node_execution_id: Some(node.clone()),
                comment: None,
            })
            .await
            .unwrap_err(),
        fixture
            .runtime
            .submit_output(SubmitOutputCommand {
                node_execution_id: node.to_string(),
                artifact: None,
            })
            .await
            .unwrap_err(),
        fixture
            .runtime
            .start_execution(StartExecutionCommand {
                workflow_name: "archive".into(),
                worktree_path: "/missing/worktree".into(),
                request: None,
            })
            .await
            .unwrap_err(),
    ];
    // Then
    assert!(
        errors
            .iter()
            .all(|error| error.to_string().contains("deletion is in progress")),
        "{errors:?}"
    );
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap(),
        before
    );
    assert_ne!(fixture.visible_root_count("/missing/worktree").await, 0);
    fixture
        .runtime
        .archive_worktree("/missing/worktree")
        .await
        .unwrap();
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Running
    );
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
    assert!(
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap()
            .iter()
            .any(|fact| matches!(fact.fact, NodeFact::ArchiveRequested(_)))
    );
}

#[tokio::test]
pub async fn test_旧実行木gc_フォルダの消失時期によらずgit登録から所属を保持する() {
    for (remove_directory, remove_before_gc) in [(false, false), (true, false), (true, true)] {
        assert_legacy_linked_worktree_gc(remove_directory, remove_before_gc).await;
    }
}

async fn assert_legacy_linked_worktree_gc(remove_directory: bool, remove_before_gc: bool) {
    // Given
    let fixture = archive_fixture();
    let (repo_dir, repo) = crate::test_support_git::create_test_repo();
    crate::test_support_git::create_initial_commit(&repo);
    let path = fixture
        .directory
        .path()
        .canonicalize()
        .unwrap()
        .join("arbitrary-linked-worktree");
    let worktree = repo.worktree("feature", &path, None).unwrap();
    let id = "00000000-0000-4000-8000-000000000996";
    let facts = SessionExecutionTreeRootFacts::new(
        id,
        releashd::test_support::integration::workflow::new_definition_id(),
        path.to_str().unwrap(),
        path.to_str().unwrap(),
        releashd::test_support::integration::providers::ProviderKind::Codex,
        None,
    )
    .unwrap();
    releashd::test_support::integration::workflow::append_fact_batch_for_seed(
        &fixture.store,
        &facts.into_facts(),
        1,
        id,
    )
    .unwrap();
    assert!(fixture
        .repository
        .location(id)
        .await
        .unwrap()
        .repository_root
        .is_none());
    let root = repo_dir.path().canonicalize().unwrap();
    let repos = Arc::new(parking_lot::RwLock::new(vec![
        root.to_string_lossy().into_owned(),
        "/unreadable-other-repository".into(),
    ]));
    let resolution = || {
        build_startup_gc_request(
            fixture.directory.path().into(),
            repos.clone(),
            &StdGcFileSystem::default(),
        )
        .live_worktrees
    };
    // When / Then
    if remove_before_gc {
        std::fs::remove_dir_all(&path).unwrap();
    }
    assert!(
        archive_removed_execution_trees(resolution().as_ref(), &fixture.runtime)
            .await
            .stopped
            .is_none()
    );
    assert!(fixture
        .repository
        .archive_snapshot_for(&[id.into()])
        .await
        .unwrap()
        .records
        .is_empty());
    let mut options = git2::WorktreePruneOptions::new();
    options.valid(true).working_tree(false);
    worktree.prune(Some(&mut options)).unwrap();
    if remove_directory && !remove_before_gc {
        std::fs::remove_dir_all(&path).unwrap();
    }
    let reopened =
        releashd::test_support::integration::workflow::ExecutionTreeArchiveFactRepository::from_backend(
            releashd::test_support::integration::workflow::FactLogReadBackend::ReadOnly(
                releashd::test_support::integration::persistence::LocalEventReadStore::open(
                    fixture.directory.path(),
                    std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
                )
                .unwrap(),
            ),
        );
    assert_eq!(
        reopened.candidate_page(None).await.unwrap()[0]
            .repository_root
            .as_deref(),
        root.to_str(),
    );
    let git_dir = root.join(".git");
    let hidden = root.join("hidden-git");
    std::fs::rename(&git_dir, &hidden).unwrap();
    assert!(
        archive_removed_execution_trees(resolution().as_ref(), &fixture.runtime)
            .await
            .stopped
            .is_none()
    );
    assert_eq!(
        tree_status(&fixture.store, id).await,
        ExecutionStatus::Running
    );
    std::fs::rename(&hidden, &git_dir).unwrap();
    assert_eq!(
        archive_removed_execution_trees(resolution().as_ref(), &fixture.runtime)
            .await
            .report
            .errors,
        0
    );
    assert_eq!(
        tree_status(&fixture.store, id).await,
        ExecutionStatus::Running
    );
    assert_eq!(path.exists(), !remove_directory);
}

#[tokio::test]
pub async fn test_記録からの操作_完了済み単独sessionは再開後もsubmitを拒否しstopを記録する() {
    use releashd::test_support::integration::workflow::WorkflowError;

    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let id = "agent-session-00000000000000000000000000000001";
    let repository = LocalAgentSessionRepository::new(fixture.store.clone());
    let mut saved = repository
        .create(
            AgentSession::create(
                id,
                WorkspaceIdentity::new("/repo"),
                "/repo",
                ProviderKind::Codex,
                Default::default(),
                AgentSessionTreeLocation::session_tree_root(id).unwrap(),
            )
            .unwrap(),
            "create-record-only-session",
        )
        .await
        .unwrap();
    fixture.host.progress.test_load_execution(id).await.unwrap();
    saved
        .session_mut()
        .associate_provider_session("provider-session", None)
        .unwrap();
    saved.session_mut().observe_provider_process_exit(Some(1));
    let mut saved = repository.save(saved, "record-only-exit").await.unwrap();
    releashd::test_support::integration::sessions::complete_successful_resume(saved.session_mut());
    repository.save(saved, "record-only-resume").await.unwrap();
    let control = fixture.restarted_host().control_plane;
    // When
    let submit_error = fixture
        .host
        .runtime
        .submit_output(SubmitOutputCommand {
            node_execution_id: id.into(),
            artifact: None,
        })
        .await
        .unwrap_err();
    let recorded = control
        .record_provider_stop(
            ProviderExecutionTreeStopCommand {
                conversation_after_stop:
                    releashd::test_support::integration::sessions::conversation_after_stop(id),
                tree_id: id.into(),
                node_execution_id: id.into(),
                binding_id: "binding-resumed".into(),
            },
            &[],
        )
        .await
        .unwrap();
    control.advance_after_provider_stop(recorded).await.unwrap();
    // Then
    assert!(matches!(submit_error, WorkflowError::InvalidState(_)));
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, id)
            .await
            .unwrap();
    assert!(records.iter().any(|record| matches!(
        record.fact,
        releashd::test_support::integration::workflow::NodeFact::ResumeRequested
    )));
    assert!(!records.iter().any(|record| matches!(
        record.fact,
        releashd::test_support::integration::workflow::NodeFact::SubmitReceived(_)
    )));
    assert!(records.iter().any(|record| matches!(
        record.fact,
        releashd::test_support::integration::workflow::NodeFact::StopReceived(_)
    )));
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        id,
    )
    .await
    .unwrap()
    .unwrap();
    let node = folded
        .aggregate
        .node_executions
        .iter()
        .find(|node| node.id == id)
        .unwrap();
    assert_eq!(node.status, NodeExecutionStatus::Completed);
    assert_eq!(
        node.completion_signals,
        releashd::test_support::integration::workflow::NodeCompletionSignalState::Pending
    );
}

#[tokio::test]
pub async fn test_起動時前進_開始時の本文が欠けた会話だけ起動失敗を記録し他の木を進める() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let failed = fixture.persist_started("  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n", "/failed").await;
    rusqlite::Connection::open(StoreLayout::new(fixture._directory.path()).database_path())
        .unwrap()
        .execute(
            "DELETE FROM started_facets WHERE tree_id = ?1",
            [&failed.id],
        )
        .unwrap();
    let healthy = fixture
        .persist_started(
            "  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n",
            "/healthy",
        )
        .await;
    let host = Arc::new(fixture.restarted_host());
    let startup = releashd::test_support::integration::workflow::WorkflowStartupUsecase::new(
        Arc::new(
            releashd::test_support::integration::workflow::StoredWorkflowStartupRepository(
                fixture.store.clone(),
            ),
        ),
        host.progress.clone(),
    );
    // When
    releashd::test_support::integration::platform::recover(
        &releashd::test_support::integration::platform::test_retrying(),
        &startup,
    )
    .await
    .unwrap();
    let failed_records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &failed.id,
    )
    .await
    .unwrap();
    let healthy_records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &healthy.id,
    )
    .await
    .unwrap();
    // Then
    assert_eq!(
        host.progress
            .test_load_execution(&failed.id)
            .await
            .unwrap()
            .state(),
        &RuntimeExecutionState::Running
    );
    assert!(failed_records
        .iter()
        .any(
            |record| record.meta.node_execution_id == failed.node_executions[0].id
                && matches!(
                    record.fact,
                    releashd::test_support::integration::workflow::NodeFact::RuntimeFailureObserved(
                        _
                    )
                )
        ));
    assert!(healthy_records.iter().any(|record| matches!(
        record.fact,
        releashd::test_support::integration::workflow::NodeFact::SessionAttached(_)
    )));
    assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 1);
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &failed.id
        )
        .await
        .unwrap(),
        failed_records
    );
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &healthy.id
        )
        .await
        .unwrap(),
        healthy_records
    );
    assert!(!host.progress.test_has_startup_retries().await);
}

#[tokio::test]
pub async fn test_起動時前進_reply喪失後は保存済みなら続行し未保存でもabortしない() {
    use releashd::test_support::integration::persistence::StoreLayout;

    for persisted in [true, false] {
        // Given
        let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
        let interrupted = fixture
            .persist_started(
                "  main: {sequence: {children: [{first: {next: nested}}, {nested: {next: exit}}]}}\n  nested: {sequence: {children: [{next: {next: exit}}]}}\n  first: {session: {provider: codex}}\n  next: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n",
                "/interrupted",
            )
            .await;
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &interrupted.id,
        )
        .await
        .unwrap();
        let first = &records
            .iter()
            .find(|record| record.meta.node_name == "first")
            .unwrap()
            .meta;
        for fact in [
            NodeFact::SubmitReceived(
                releashd::test_support::integration::workflow::SubmitReceivedFact {
                    request_id: None,
                },
            ),
            NodeFact::StopReceived(
                releashd::test_support::integration::workflow::StopReceivedFact {
                    activity_after_stop: Default::default(),
                    result_summary: None,
                    token_usage: None,
                },
            ),
        ] {
            releashd::test_support::integration::workflow::append_single_fact(
                &fixture.store,
                first,
                &fact,
                2000,
            )
            .await
            .unwrap();
        }
        let healthy = fixture
            .persist_started(
                "  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n",
                "/healthy",
            )
            .await;
        if !persisted {
            let connection = rusqlite::Connection::open(
                StoreLayout::new(fixture._directory.path()).database_path(),
            )
            .unwrap();
            connection.execute_batch("CREATE TRIGGER fail_startup_advance BEFORE INSERT ON node_events WHEN NEW.event_type = 'started' AND NEW.node_name = 'next' BEGIN SELECT RAISE(ABORT, 'injected advancement failure'); END;").unwrap();
        }
        let host = Arc::new(fixture.restarted_host());
        let startup = releashd::test_support::integration::workflow::WorkflowStartupUsecase::new(
            Arc::new(
                releashd::test_support::integration::workflow::StoredWorkflowStartupRepository(
                    fixture.store.clone(),
                ),
            ),
            host.progress.clone(),
        );
        // 二つの実行木のどちらが先に追記しても、最初の応答を失わせる。
        for _ in [&interrupted, &healthy] {
            fixture.store.fault_injector().arm_drop_reply();
        }

        // When
        let result = releashd::test_support::integration::platform::recover(
            &releashd::test_support::integration::platform::test_retrying(),
            &startup,
        )
        .await;
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &interrupted.id,
        )
        .await
        .unwrap();
        let healthy_records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &healthy.id,
        )
        .await
        .unwrap();

        // Then
        assert_eq!(result.is_ok(), persisted, "{result:?}");
        for name in ["nested", "next"] {
            assert_eq!(
                records
                    .iter()
                    .filter(|record| record.meta.node_name == name
                        && matches!(record.fact, NodeFact::Started(_)))
                    .count(),
                usize::from(persisted)
            );
        }
        assert_eq!(
            records
                .iter()
                .filter(|record| record.meta.node_name == "next"
                    && matches!(record.fact, NodeFact::SessionAttached(_)))
                .count(),
            usize::from(persisted)
        );

        assert_eq!(
            host.progress
                .test_load_execution(&interrupted.id)
                .await
                .unwrap()
                .state(),
            &RuntimeExecutionState::Running
        );
        assert!(healthy_records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::SessionAttached(_))));
        assert_eq!(
            fixture.sessions.activated.lock().unwrap().len(),
            1 + usize::from(persisted)
        );
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &interrupted.id
            )
            .await
            .unwrap(),
            records
        );
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &healthy.id
            )
            .await
            .unwrap(),
            healthy_records
        );
        assert!(!host.progress.test_has_startup_retries().await);
    }
}

#[tokio::test]
pub async fn test_起動時session紐付け_reply喪失後は保存済みなら起動し未保存でもabortしない() {
    for persisted in [true, false] {
        // Given
        let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
        let interrupted = fixture
            .persist_started(
                "  main: {fanout: {children: [one, two]}}\n  one: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n  two: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n",
                "/interrupted",
            )
            .await;
        let healthy = fixture
            .persist_started(
                "  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n",
                "/healthy",
            )
            .await;
        if !persisted {
            let connection = rusqlite::Connection::open(
                StoreLayout::new(fixture._directory.path()).database_path(),
            )
            .unwrap();
            connection.execute_batch("CREATE TRIGGER fail_session_attachment BEFORE INSERT ON node_events WHEN NEW.event_type = 'session_attached' AND NEW.node_name = 'two' BEGIN SELECT RAISE(ABORT, 'injected attachment failure'); END;").unwrap();
        }
        let host = Arc::new(fixture.restarted_host());
        let startup = releashd::test_support::integration::workflow::WorkflowStartupUsecase::new(
            Arc::new(
                releashd::test_support::integration::workflow::StoredWorkflowStartupRepository(
                    fixture.store.clone(),
                ),
            ),
            host.progress.clone(),
        );
        // 二つの実行木のどちらが先に追記しても、最初の応答を失わせる。
        for _ in [&interrupted, &healthy] {
            fixture.store.fault_injector().arm_drop_reply();
        }

        // When
        let result = releashd::test_support::integration::platform::recover(
            &releashd::test_support::integration::platform::test_retrying(),
            &startup,
        )
        .await;
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &interrupted.id,
        )
        .await
        .unwrap();
        let healthy_records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &healthy.id,
        )
        .await
        .unwrap();

        // Then
        assert_eq!(result.is_ok(), persisted, "{result:?}");
        for name in ["one", "two"] {
            assert_eq!(
                records
                    .iter()
                    .filter(|record| record.meta.node_name == name
                        && matches!(record.fact, NodeFact::SessionAttached(_)))
                    .count(),
                usize::from(persisted)
            );
        }

        assert!(host
            .progress
            .test_load_execution(&interrupted.id)
            .await
            .unwrap()
            .is_active());
        assert!(healthy_records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::SessionAttached(_))));
        assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 3);
        assert_eq!(
            fixture.sessions.activated.lock().unwrap().len(),
            1 + 2 * usize::from(persisted)
        );
        assert_eq!(
            fixture.sessions.live_sessions.lock().unwrap().len(),
            1 + 2 * usize::from(persisted)
        );
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &interrupted.id
            )
            .await
            .unwrap(),
            records
        );
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &healthy.id
            )
            .await
            .unwrap(),
            healthy_records
        );
        assert!(!host.progress.test_has_startup_retries().await);
    }
}

#[tokio::test]
pub async fn test_commit排他_別実行木のcommitとcommand起動判定を妨げない() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let first = fixture
        .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
        .await;
    let second = fixture
        .persist_started("  main: {command: {run: 'true'}}\n", "/other")
        .await;
    let lock = fixture.host.progress.test_commit_lock(&first.id).await;
    let guard = lock.lock().await;
    let first_input = command_input(&first);
    let mut same = Box::pin(first_input.record_spawn(&fixture.host.progress, "true".into()));
    assert!(futures_util::poll!(same.as_mut()).is_pending());

    // When / Then
    let second_input = command_input(&second);
    let mut other = Box::pin(second_input.record_spawn(&fixture.host.progress, "true".into()));
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(5), other.as_mut())
            .await
            .expect("timed out waiting for other tree spawn commit, still pending while first tree locked")
            .unwrap()
    );
    drop(other);
    fixture.archive_tree(&second.id).await.unwrap();
    let mut spawn = Box::pin(second_input.start(&fixture.host.progress));
    tokio::time::timeout(std::time::Duration::from_secs(5), spawn.as_mut())
        .await
        .expect("timed out waiting for archived tree launch check, still pending while first tree locked")
        .unwrap();
    assert!(fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .is_empty());
    assert!(futures_util::poll!(same.as_mut()).is_pending());
    drop(guard);
    assert!(same.await.unwrap());
}

fn command_input(snapshot: &workflow_execution_ExecutionTree) -> TestCommand {
    TestCommand::new(
        &snapshot.node_executions[0],
        &snapshot.worktree_path,
        "true",
    )
}

fn command_output() -> CommandOutput {
    CommandOutput {
        stdout_value: None,
        exit_code: 0,
        stdout: "done".into(),
        stderr: String::new(),
        duration_ms: 1,
    }
}

#[tokio::test]
pub async fn test_空の並列実行_上限を超えた進行を保存せず起点のコマンドに失敗を記録する() {
    use releashd::test_support::integration::workflow;
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started(
            r#"  main:
    sequence:
      children:
        - list: {next: review_files}
        - review_files: {inputs: {files: list.files}, next: review_files}
  list: {command: {run: 'true'}, artifact: result}
  review_files: {input: [files], fanout: {children: [{work: {each: files}}]}}
  work: {command: {run: echo}}
schemas:
  result: {type: object, properties: {files: {type: array, items: file}}, required: [files]}
  file: {type: string}
"#,
            "/repo",
        )
        .await;
    let list = snapshot
        .node_executions
        .iter()
        .find(|node| node.node_name == "list")
        .unwrap();
    let mut input = TestCommand::new(list, &snapshot.worktree_path, "true");
    input.set_contract("result".into());
    let output = CommandOutput {
        stdout_value: Some(workflow::workflow_value_from_json(
            serde_json::json!({"files":[]}),
        )),
        stdout: r#"{"files":[]}"#.into(),
        ..command_output()
    };
    // When
    input
        .finish(&fixture.host.progress, CommandExit::Exited(output))
        .await;
    let records = workflow::read_tree_records(&fixture.store, &snapshot.id)
        .await
        .unwrap();
    // Then
    assert!(records.iter().any(|record|record.meta.node_execution_id==list.id && matches!(&record.fact,NodeFact::RuntimeFailureObserved(failure) if failure.reason.contains("fanout without children to run completed 1000 times in a row"))),"{records:?}");
    assert!(!records
        .iter()
        .any(|record| record.meta.node_name == "review_files"
            || matches!(
                record.fact,
                NodeFact::ExecutionCompleted | NodeFact::ArtifactProduced(_)
            )));
}

#[tokio::test]
pub async fn test_command反映_登録なしの起動と結果を保存し確定後は理由をログに残す() {
    // Given
    releashd::test_support::integration::platform::install_capturing_logger();
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
        .await;
    let host = fixture.restarted_host();
    let input = command_input(&snapshot);
    // When
    assert!(input
        .record_spawn(&host.progress, "true".into())
        .await
        .unwrap());
    input
        .clone()
        .commit_output(&host.progress, command_output())
        .await
        .unwrap();
    let completed = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    input
        .clone()
        .commit_output(&host.progress, command_output())
        .await
        .unwrap();
    assert!(!input
        .record_spawn(&host.progress, "late".into())
        .await
        .unwrap());
    input
        .fail(&host.progress, "late failure".into())
        .await
        .unwrap();
    // Then
    assert!(completed.iter().any(|record| matches!(
        record.fact,
        releashd::test_support::integration::workflow::NodeFact::CommandSpawned(_)
    )));
    assert!(completed.iter().any(|record| matches!(
        record.fact,
        releashd::test_support::integration::workflow::NodeFact::ExecutionCompleted
    )));
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id
        )
        .await
        .unwrap(),
        completed
    );
    let warnings = releashd::test_support::integration::platform::captured_warning_messages();
    assert_eq!(
        warnings
            .iter()
            .filter(
                |message| message.contains(&input.launch.node_execution_id.to_string())
                    && message.contains("was not applied: execution tree is terminal")
            )
            .count(),
        3
    );
}

#[tokio::test]
pub async fn test_command失敗_登録なしの最新attemptに保存し別attemptは反映しない() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
        .await;
    let host = fixture.restarted_host();
    let input = command_input(&snapshot);
    // When
    input
        .fail(&host.progress, "process wait failed".into())
        .await
        .unwrap();
    let before = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    let mut stale = input.clone();
    stale.next_attempt();
    stale
        .fail(&host.progress, "wrong attempt".into())
        .await
        .unwrap();
    // Then
    assert!(before.iter().any(|record| matches!(
        record.fact,
        releashd::test_support::integration::workflow::NodeFact::RuntimeFailureObserved(_)
    )));
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id
        )
        .await
        .unwrap(),
        before
    );
}

#[tokio::test]
pub async fn test_commit結果不明_一部や別内容は競合とし保存済みbatchは再追記しない() {
    for change in ["partial", "session", "timestamp", "complete"] {
        // Given
        let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
        let snapshot = fixture
            .persist_started("  main: {session: {provider: codex}}\n", "/repo")
            .await;
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap();
        let head = records.last().unwrap().seq;
        use releashd::test_support::integration::workflow as wf;
        let pending = |timestamp, fact| wf::PendingNodeFact {
            meta: records[0].meta.clone(),
            timestamp,
            fact,
        };
        let events = [
            pending(
                2.0,
                wf::NodeFact::SessionAttached(wf::SessionAttachedFact {
                    session_id: "expected-session".into(),
                    provider_session_id: None,
                    transcript_ref: None,
                    initial_instruction_admitted: false,
                }),
            ),
            pending(
                3.0,
                wf::NodeFact::StopReceived(wf::StopReceivedFact {
                    activity_after_stop: Default::default(),
                    result_summary: None,
                    token_usage: None,
                }),
            ),
        ];
        let mut concurrent = events.to_vec();
        match change {
            "partial" => concurrent.truncate(1),
            "session" => {
                let wf::NodeFact::SessionAttached(attached) = &mut concurrent[0].fact else {
                    unreachable!()
                };
                attached.session_id = "other-session".into();
            }
            "timestamp" => concurrent[0].timestamp += 1.0,
            "complete" => concurrent.push(pending(4.0, wf::NodeFact::ExecutionCompleted)),
            _ => unreachable!(),
        }
        wf::append_canonical_events(&fixture.store, &concurrent)
            .await
            .unwrap();
        let before = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap();
        fixture.store.fault_injector().arm_drop_reply();

        // When
        use wf::ExecutionTreeRepository;
        let result = wf::ExecutionTreeFactRepository::new(Some(fixture.store.clone()))
            .append(
                &wf::ExecutionTreeId::parse(&snapshot.id).unwrap(),
                wf::ExecutionTreeRevision::new(head),
                &events,
            )
            .await;

        // Then
        if change == "complete" {
            result.unwrap();
        } else {
            assert!(
                matches!(result, Err(WorkflowError::Conflict(_))),
                "{result:?}"
            );
        }
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &snapshot.id
            )
            .await
            .unwrap(),
            before
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub async fn test_commit結果不明_記録を読み直せなければ保存成功にしない() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started("  main: {session: {provider: codex}}\n", "/repo")
        .await;
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    let head = records.last().unwrap().seq;
    use releashd::test_support::integration::workflow as wf;
    use wf::ExecutionTreeRepository;
    let event = wf::PendingNodeFact {
        meta: records[0].meta.clone(),
        timestamp: 2.0,
        fact: wf::NodeFact::SessionAttached(wf::SessionAttachedFact {
            session_id: "expected-session".into(),
            provider_session_id: None,
            transcript_ref: None,
            initial_instruction_admitted: false,
        }),
    };
    let stall = fixture.store.fault_injector().arm_node_event_append_stall();
    fixture.store.fault_injector().arm_drop_reply();
    let repository = wf::ExecutionTreeFactRepository::new(Some(fixture.store.clone()));
    let commit = tokio::spawn(async move {
        repository
            .append(
                &wf::ExecutionTreeId::parse(&snapshot.id).unwrap(),
                wf::ExecutionTreeRevision::new(head),
                &[event],
            )
            .await
    });
    stall.wait_until_arrived();

    // When
    let connection =
        rusqlite::Connection::open(StoreLayout::new(fixture._directory.path()).database_path())
            .unwrap();
    connection
        .execute_batch("ALTER TABLE node_events RENAME TO unavailable_node_events;")
        .unwrap();
    stall.release();
    let error = commit.await.unwrap().unwrap_err();

    // Then
    assert!(matches!(
        error,
        WorkflowError::Technical(releashd::test_support::integration::workflow::WorkflowTechnicalFailure::Store(failure)) if failure.to_string().contains("control-plane commit readback failed") && releashd::test_support::integration::transport::ConnectFailure::connect_code(&failure) == connectrpc::ErrorCode::Internal
    ));
}

#[tokio::test]
pub async fn test_commit競合_候補作成後に外部が保存した事実を上書きしない() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started("  main: {session: {provider: codex}}\n", "/repo")
        .await;
    let (before, revision) = fixture
        .host
        .progress
        .test_load_execution_at(&snapshot.id)
        .await
        .unwrap();
    let mut candidate = before.clone();
    candidate.complete();
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &fixture.store,
        &records[0].meta,
        &NodeFact::StopReceived(
            releashd::test_support::integration::workflow::StopReceivedFact {
                activity_after_stop: Default::default(),
                result_summary: None,
                token_usage: None,
            },
        ),
        ((current_timestamp() + 0.001) * 1000.0) as i64,
    )
    .await
    .unwrap();
    let advanced = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    // When
    let error = fixture
        .host
        .progress
        .test_commit_transition(
            &snapshot.id,
            revision,
            &before,
            &candidate,
            &[facts::PendingNodeFact {
                meta: records[0].meta.clone(),
                fact: NodeFact::ExecutionCompleted,
                timestamp: current_timestamp(),
            }],
        )
        .await
        .unwrap_err();
    // Then
    assert!(matches!(error, WorkflowError::Conflict(_)));
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id
        )
        .await
        .unwrap(),
        advanced
    );
}

#[tokio::test]
pub async fn test_command反映_実行木がない場合は起動と結果と失敗の不反映理由を残す() {
    // Given
    releashd::test_support::integration::platform::install_capturing_logger();
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
        .await;
    let mut input = command_input(&snapshot);
    let missing_id = format!("missing-{}", snapshot.id);
    input.set_tree_id(missing_id.clone());
    // When
    assert!(!input
        .record_spawn(&fixture.host.progress, "true".into())
        .await
        .unwrap());
    input
        .clone()
        .commit_output(&fixture.host.progress, command_output())
        .await
        .unwrap();
    input
        .fail(&fixture.host.progress, "missing".into())
        .await
        .unwrap();
    // Then
    let warnings = releashd::test_support::integration::platform::captured_warning_messages();
    assert_eq!(
        warnings
            .iter()
            .filter(|message| message.contains(&missing_id)
                && message.contains("was not applied: execution tree was not found"))
            .count(),
        3
    );
    assert!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &missing_id
        )
        .await
        .unwrap()
        .is_empty()
    );
}

#[tokio::test]
pub async fn test_記録からの承認_外部writerの完了信号で承認待ちになったnodeを承認する() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started(
            "  main: {sequence: {children: [{review: {approval: true, next: exit}}]}}\n  review: {session: {provider: codex}}\n",
            "/repo",
        )
        .await;
    let before = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap();
    let node = &before.node_executions[1];
    let meta = stored_meta(&fixture.store, &before.id, node.id.as_str()).await;
    for (meta, fact) in [
        (
            meta.clone(),
            NodeFact::SubmitReceived(facts::SubmitReceivedFact { request_id: None }),
        ),
        (meta, stopped()),
    ] {
        facts::append_single_fact(
            &fixture.store,
            &meta,
            &fact,
            (current_timestamp() * 1000.0) as i64,
        )
        .await
        .unwrap();
    }
    let control = fixture.host.clone().control_plane;
    // When
    control
        .resolve_approval(ApprovalCommand {
            execution_id: before.id.clone(),
            node_name: node.node_name.clone(),
            node_execution_id: Some(node.id.clone()),
            comment: None,
        })
        .await
        .unwrap();
    // Then
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &before.id,
    )
    .await
    .unwrap();
    assert!(records
        .iter()
        .any(|record| matches!(record.fact, NodeFact::ApprovalGranted(_))));
    assert!(records
        .iter()
        .any(|record| matches!(record.fact, NodeFact::ExecutionCompleted)));
}

#[tokio::test]
pub async fn test_記録からのretry_外部writerが作った最新attemptを再試行する() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started(
            "  main:\n    command: {run: 'true', env: {DOC: document}}\n    input: [document]\n",
            fixture._directory.path().to_str().unwrap(),
        )
        .await;
    let before = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap();
    let node = &before.node_executions[0];
    let next_id = uuid::Uuid::new_v4().to_string();
    let meta = stored_meta(&fixture.store, &before.id, node.id.as_str()).await;
    let mut next = meta.clone();
    next.node_execution_id = facts::NodeExecutionId::new(next_id.clone()).unwrap();
    next.attempt = 2;
    for (meta, fact) in [
        (meta, NodeFact::RetryRequested),
        (
            next,
            NodeFact::Started(facts::StartedFact {
                definition_id: node.definition_id.clone(),
                inheritance: Default::default(),
                parent: node.parent.clone(),
                root: None,
            }),
        ),
    ] {
        facts::append_single_fact(
            &fixture.store,
            &meta,
            &fact,
            (current_timestamp() * 1000.0) as i64,
        )
        .await
        .unwrap();
    }
    let control = fixture.host.clone().control_plane;
    // When
    control
        .retry_node(RetryNodeCommand {
            execution_id: before.id.clone(),
            node_execution_id: next_id.clone(),
        })
        .await
        .unwrap();
    fixture.wait_startup_retries().await;
    // Then
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &before.id,
    )
    .await
    .unwrap();
    assert!(records
        .iter()
        .any(|record| record.meta.node_execution_id == next_id.as_str()
            && matches!(record.fact, NodeFact::RetryRequested)));
    assert!(records
        .iter()
        .any(|record| record.meta.attempt == 3 && matches!(record.fact, NodeFact::Started(_))));
    assert!(fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .is_empty());
}

#[tokio::test]
pub async fn test_command結果競合_最新記録で成功を保存し終端なら理由付きで反映しない() {
    for abort in [false, true] {
        // Given
        releashd::test_support::integration::platform::install_capturing_logger();
        let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
        let snapshot = fixture
            .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
            .await;
        let input = command_input(&snapshot);
        let meta = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap()[0]
            .meta
            .clone();
        let commit_lock = fixture.host.progress.test_commit_lock(&snapshot.id).await;
        let guard = commit_lock.lock().await;
        let mut completion = Box::pin(input.clone().finish(
            &fixture.host.progress,
            CommandExit::Exited(command_output()),
        ));
        crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
            completion.as_mut(),
            || Arc::strong_count(&commit_lock) > 1,
        )
        .await;
        // When
        releashd::test_support::integration::workflow::append_single_fact(
            &fixture.store,
            &meta,
            &if abort {
                NodeFact::ExecutionCompleted
            } else {
                NodeFact::CommandSpawned(
                    releashd::test_support::integration::workflow::CommandSpawnedFact {
                        display_command: "external".into(),
                        shell: None,
                        cwd: None,
                    },
                )
            },
            2000,
        )
        .await
        .unwrap();
        let before = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap();
        drop(guard);
        completion.await;
        // Then
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap();
        assert!(!records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
        if abort {
            assert_eq!(records, before);
            assert!(
                releashd::test_support::integration::platform::captured_warning_messages()
                    .iter()
                    .any(
                        |message| message.contains(&input.launch.node_execution_id.to_string())
                            && message.contains("was not applied: execution tree is terminal")
                    )
            );
        } else {
            assert_eq!(
                records
                    .iter()
                    .filter(|record| matches!(record.fact, NodeFact::ArtifactProduced(_)))
                    .count(),
                1
            );
            assert_eq!(
                records
                    .iter()
                    .filter(|record| matches!(record.fact, NodeFact::ExecutionCompleted))
                    .count(),
                1
            );
            let execution = fixture
                .host
                .progress
                .test_load_execution(&snapshot.id)
                .await
                .unwrap();
            assert_eq!(
                execution.node_executions[0]
                    .artifact
                    .as_ref()
                    .unwrap()
                    .get("ok")
                    .unwrap()
                    .as_bool()
                    .unwrap(),
                true
            );
        }
    }
}

#[tokio::test]
pub async fn test_操作競合_command結果は4回を超えて収束し障害事実を追加しない() {
    const CONFLICT_COUNT: usize = 5;
    {
        // Given
        releashd::test_support::integration::platform::install_capturing_logger();
        let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
        let snapshot = fixture
            .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
            .await;
        let input = command_input(&snapshot);
        let meta = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap()[0]
            .meta
            .clone();
        let commit_lock = fixture.host.progress.test_commit_lock(&snapshot.id).await;
        let mut guard = commit_lock.lock().await;
        let mut operation = Box::pin(input.finish(
            &fixture.host.progress,
            CommandExit::Exited(command_output()),
        ));
        // When
        for attempt in 0..CONFLICT_COUNT {
            crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
                operation.as_mut(),
                || Arc::strong_count(&commit_lock) > 1,
            )
            .await;
            releashd::test_support::integration::workflow::append_single_fact(
                &fixture.store,
                &meta,
                &NodeFact::CommandSpawned(
                    releashd::test_support::integration::workflow::CommandSpawnedFact {
                        display_command: format!("external-{attempt}"),
                        shell: None,
                        cwd: None,
                    },
                ),
                2000 + attempt as i64 * 1000,
            )
            .await
            .unwrap();
            if attempt + 1 == CONFLICT_COUNT {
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
        operation.await;
        // Then
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::CommandSpawned(_)))
                .count(),
            CONFLICT_COUNT
        );
        assert!(!records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
        assert!(!fixture
            .host
            .progress
            .test_load_execution(&snapshot.id)
            .await
            .unwrap()
            .is_active());
    }
}

#[tokio::test]
pub async fn test_command起動失敗競合_最新attemptへ保存し終端や更新済みattemptは理由付きで反映しない(
) {
    for spawned in [true, false] {
        for change in ["current", "abort", "retry"] {
            // Given
            releashd::test_support::integration::platform::install_capturing_logger();
            let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
            let snapshot = fixture
                .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
                .await;
            let input = command_input(&snapshot);
            let commit_lock = fixture.host.progress.test_commit_lock(&snapshot.id).await;
            let guard = commit_lock.lock().await;
            let mut operation = Box::pin(async {
                if spawned {
                    input
                        .record_spawn(&fixture.host.progress, "true".into())
                        .await
                } else {
                    input
                        .fail(&fixture.host.progress, "process wait failed".into())
                        .await
                        .map(|()| true)
                }
            });
            crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
                operation.as_mut(),
                || Arc::strong_count(&commit_lock) > 1,
            )
            .await;
            // When
            let node = &snapshot.node_executions[0];
            let meta = stored_meta(&fixture.store, &snapshot.id, node.id.as_str()).await;
            let changes = match change {
                "abort" => vec![(meta, NodeFact::ExecutionCompleted)],
                "retry" => {
                    let mut next = meta.clone();
                    next.node_execution_id =
                        facts::NodeExecutionId::new(uuid::Uuid::new_v4().to_string()).unwrap();
                    next.attempt += 1;
                    vec![
                        (meta, NodeFact::RetryRequested),
                        (
                            next,
                            NodeFact::Started(facts::StartedFact {
                                definition_id: node.definition_id.clone(),
                                inheritance: Default::default(),
                                parent: None,
                                root: None,
                            }),
                        ),
                    ]
                }
                _ => vec![(
                    meta,
                    crate::usecase_workflow_execution_progress::command_spawned("external".into()),
                )],
            };
            for (meta, fact) in changes {
                facts::append_single_fact(
                    &fixture.store,
                    &meta,
                    &fact,
                    (current_timestamp() * 1000.0) as i64,
                )
                .await
                .unwrap();
            }
            let before = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                input.launch.execution_tree_id.as_str(),
            )
            .await
            .unwrap();
            drop(guard);
            let applied = operation.await.unwrap();
            // Then
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                input.launch.execution_tree_id.as_str(),
            )
            .await
            .unwrap();
            if change == "current" {
                assert!(applied);
                assert_eq!(records.len(), before.len() + 1);
                assert_eq!(&records[..before.len()], before);
                let record = records.last().unwrap();
                assert_eq!(
                    record.meta.node_execution_id,
                    input.launch.node_execution_id
                );
                assert_eq!(record.meta.attempt, snapshot.node_executions[0].attempt);
                if spawned {
                    assert!(
                        matches!(&record.fact, NodeFact::CommandSpawned(fact) if fact.display_command == "true")
                    );
                } else {
                    assert!(
                        matches!(&record.fact, NodeFact::RuntimeFailureObserved(fact) if fact.reason == "process wait failed" && fact.failure_kind == NodeExecutionFailureKind::InfrastructureCrash)
                    );
                }
            } else {
                if spawned {
                    assert!(!applied);
                }
                assert_eq!(records, before);
                let reason = if change == "abort" {
                    "execution tree is terminal"
                } else {
                    "command NodeExecution is no longer running"
                };
                assert!(
                    releashd::test_support::integration::platform::captured_warning_messages()
                        .iter()
                        .any(|message| message
                            .contains(&input.launch.node_execution_id.to_string())
                            && message.contains("was not applied")
                            && message.contains(reason))
                );
            }
        }
    }
}

#[tokio::test]
pub async fn test_command起動と失敗_五回競合しても対象の事実を一度だけ保存する() {
    const CONFLICT_COUNT: usize = 5;
    for spawned in [true, false] {
        // Given
        releashd::test_support::integration::platform::install_capturing_logger();
        let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
        let snapshot = fixture
            .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
            .await;
        let input = command_input(&snapshot);
        let commit_lock = fixture.host.progress.test_commit_lock(&snapshot.id).await;
        let mut guard = commit_lock.lock().await;
        let mut operation = Box::pin(async {
            if spawned {
                assert!(input
                    .record_spawn(&fixture.host.progress, "true".into())
                    .await
                    .unwrap());
            } else {
                input.clone().finish(&fixture.host.progress, CommandExit::Failed(releashd::test_support::integration::platform::TechnicalFailure { nature: releashd::test_support::integration::platform::TechnicalFailureNature::Other, message: "process wait failed".into() }.into()))
                    .await;
            }
        });
        // When
        for attempt in 0..CONFLICT_COUNT {
            crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
                operation.as_mut(),
                || Arc::strong_count(&commit_lock) > 1,
            )
            .await;
            let meta = stored_meta(
                &fixture.store,
                input.launch.execution_tree_id.as_str(),
                input.launch.node_execution_id.as_str(),
            )
            .await;
            facts::append_single_fact(
                &fixture.store,
                &meta,
                &command_spawned(format!("external-{attempt}")),
                (current_timestamp() * 1000.0) as i64,
            )
            .await
            .unwrap();
            if attempt + 1 == CONFLICT_COUNT {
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
        operation.await;
        // Then
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            input.launch.execution_tree_id.as_str(),
        )
        .await
        .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::CommandSpawned(_)))
                .count(),
            CONFLICT_COUNT + usize::from(spawned)
        );
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_)))
                .count(),
            usize::from(!spawned)
        );
    }
}

#[tokio::test]
pub async fn test_session準備競合_最新記録で紐付けを再評価し準備を繰り返さない() {
    const CONFLICT_COUNT: usize = 5;
    for change in ["sibling", "abort", "attached", "repeated"] {
        // Given
        let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
        let snapshot = fixture.persist_started(
            "  main: {fanout: {children: [work, other]}}\n  work: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n  other: {command: {run: 'must-not-start'}}",
            "/repo",
        ).await;
        let execution = fixture
            .host
            .progress
            .test_load_execution(&snapshot.id)
            .await
            .unwrap();
        let target = execution
            .node_executions
            .iter()
            .find(|node| node.node_name == "work")
            .unwrap();
        let sibling = execution
            .node_executions
            .iter()
            .find(|node| node.node_name == "other")
            .unwrap();
        let starts = vec![NodeStart::Leaf(
            execution.leaf_start_for(&target.id).unwrap(),
        )];
        let commit_lock = fixture.host.progress.test_commit_lock(&snapshot.id).await;
        let mut guard = commit_lock.lock().await;
        let mut operation = Box::pin(fixture.host.progress.test_start_nodes(
            &snapshot.id,
            "/repo",
            starts,
        ));
        let attempts = if change == "repeated" {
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
            let (node, fact) = match change {
                "abort" => (
                    execution.node_executions[0].id.as_str(),
                    NodeFact::ExecutionCompleted,
                ),
                "attached" => (target.id.as_str(), attached("external-session")),
                _ => (
                    sibling.id.as_str(),
                    command_spawned(format!("external-{attempt}")),
                ),
            };
            let meta = stored_meta(&fixture.store, &snapshot.id, node).await;
            facts::append_single_fact(
                &fixture.store,
                &meta,
                &fact,
                (current_timestamp() * 1000.0) as i64,
            )
            .await
            .unwrap();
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
        if matches!(change, "sibling" | "repeated") {
            result.unwrap();
            assert!(fixture.sessions.rolled_back.lock().unwrap().is_empty());
            assert_eq!(
                fixture.sessions.activated.lock().unwrap().as_slice(),
                &[target.id.to_string()]
            );
        } else {
            let error = result.unwrap_err();
            assert!(matches!(error, WorkflowError::InvalidState(_)));
            assert_eq!(
                fixture.sessions.rolled_back.lock().unwrap().as_slice(),
                &[target.id.to_string()]
            );
            assert!(fixture.sessions.activated.lock().unwrap().is_empty());
        }
        assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 1);
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::SessionAttached(_)))
                .count(),
            usize::from(matches!(change, "sibling" | "attached" | "repeated"))
        );
        assert!(!records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
        let latest = fixture
            .host
            .progress
            .test_load_execution(&snapshot.id)
            .await
            .unwrap();
        let expected = match change {
            "sibling" | "repeated" => Some(format!("agent-{}", target.id)),
            "attached" => Some("external-session".into()),
            _ => None,
        };
        assert_eq!(
            latest.connected_session(&target.id).map(str::to_owned),
            expected
        );
    }
}

#[tokio::test]
pub async fn test_自動再起動競合_五回の競合後も再試行し終端では中止する() {
    const CONFLICT_COUNT: usize = 5;
    for change in ["sibling", "abort", "repeated"] {
        // Given
        let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
        let snapshot = fixture.persist_started(
            "  main: {fanout: {children: [work, other]}}\n  work: {command: {run: 'must-not-start'}}\n  other: {command: {run: 'must-not-start'}}",
            "/repo",
        ).await;
        let execution = fixture
            .host
            .progress
            .test_load_execution(&snapshot.id)
            .await
            .unwrap();
        let target = execution
            .node_executions
            .iter()
            .find(|node| node.node_name == "work")
            .unwrap();
        let sibling = execution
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
                .test_restart_attempt(&snapshot.id, &target.id),
        );
        let attempts = if change == "repeated" {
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
            let (node, fact) = match change {
                "abort" => (
                    execution.node_executions[0].id.as_str(),
                    NodeFact::ExecutionCompleted,
                ),
                _ => (
                    sibling.id.as_str(),
                    command_spawned(format!("external-{attempt}")),
                ),
            };
            let meta = stored_meta(&fixture.store, &snapshot.id, node).await;
            facts::append_single_fact(
                &fixture.store,
                &meta,
                &fact,
                (current_timestamp() * 1000.0) as i64,
            )
            .await
            .unwrap();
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
            "sibling" | "repeated" => {
                let start = result.unwrap().unwrap();
                assert_ne!(start.node_execution_id(), &target.id);
                let latest = fixture
                    .host
                    .progress
                    .test_load_execution(&snapshot.id)
                    .await
                    .unwrap();
                assert_eq!(
                    latest
                        .node_execution(start.node_execution_id())
                        .unwrap()
                        .attempt,
                    target.attempt + 1
                );
                assert!(fixture
                    .host
                    .progress
                    .test_restart_attempt(&snapshot.id, &target.id)
                    .await
                    .unwrap()
                    .is_none());
            }
            "abort" => assert!(result.unwrap().is_none()),
            _ => unreachable!(),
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
                .filter(|record| matches!(record.fact, NodeFact::RetryRequested))
                .count(),
            usize::from(matches!(change, "sibling" | "repeated"))
        );
        assert!(!records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
    }
}

#[tokio::test]
pub async fn test_自動再起動_先行nodeのエラーを後続の起動成功nodeへ記録しない() {
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture.persist_started(
        "  main: {fanout: {children: [work, other]}}\n  work: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n  other: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}",
        "/repo",
    ).await;
    let execution = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap();
    let target = execution
        .node_executions
        .iter()
        .find(|node| node.node_name == "work")
        .unwrap();
    let sibling = execution
        .node_executions
        .iter()
        .find(|node| node.node_name == "other")
        .unwrap();
    let meta = stored_meta(&fixture.store, &snapshot.id, target.id.as_str()).await;
    facts::append_single_fact(
        &fixture.store,
        &meta,
        &attached("unavailable-session"),
        (current_timestamp() * 1000.0) as i64,
    )
    .await
    .unwrap();
    *fixture.sessions.presence_error_session.lock().unwrap() = Some("unavailable-session".into());

    // When
    fixture
        .host
        .progress
        .test_schedule_startup_retries(
            &snapshot.id,
            "/repo",
            [target, sibling]
                .map(|node| {
                    facts::FailedNodeStart {
                id: node.id.clone(),
                kind: releashd::test_support::integration::platform::Failure::Business(
                    releashd::test_support::integration::platform::BusinessFailure::VersionConflict,
                ),
            }
                })
                .to_vec(),
        )
        .await;
    fixture.wait_startup_retries().await;

    // Then
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    let failures: Vec<_> = records
        .iter()
        .filter(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_)))
        .collect();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].meta.node_execution_id, target.id);
    let latest = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap();
    let restarted = latest
        .node_executions
        .iter()
        .find(|node| node.node_name == "other" && node.attempt == sibling.attempt + 1)
        .unwrap();
    assert_eq!(
        fixture.sessions.activated.lock().unwrap().as_slice(),
        &[restarted.id.to_string()]
    );
    assert!(restarted.status.is_active());
    assert!(records
        .iter()
        .any(|record| record.meta.node_execution_id == restarted.id
            && matches!(record.fact, NodeFact::SessionAttached(_))));
    assert!(!records
        .iter()
        .any(|record| record.meta.node_execution_id == restarted.id
            && matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
}

#[tokio::test]
pub async fn test_node事実追記_sqlite混雑をruntimeとconnectまで保持する() {
    use connectrpc::ErrorCode;
    use releashd::test_support::integration::transport::ConnectFailure;
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let snapshot = fixture
        .persist_started("  main: {session: {provider: codex}}\n", "/repo")
        .await;
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    let head = records.last().unwrap().seq;
    let connection =
        rusqlite::Connection::open(StoreLayout::new(fixture._directory.path()).database_path())
            .unwrap();
    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
    use facts::ExecutionTreeRepository;
    let event = facts::PendingNodeFact {
        meta: records[0].meta.clone(),
        timestamp: 3.0,
        fact: stopped(),
    };
    // When
    let error = facts::ExecutionTreeFactRepository::new(Some(fixture.store.clone()))
        .append(
            &facts::ExecutionTreeId::new(&snapshot.id).unwrap(),
            facts::ExecutionTreeRevision::new(head),
            std::slice::from_ref(&event),
        )
        .await
        .unwrap_err();
    let batch_error = facts::append_single_fact(&fixture.store, &event.meta, &event.fact, 3000)
        .await
        .unwrap_err();
    connection.execute_batch("ROLLBACK").unwrap();
    // Then
    assert_eq!(error.connect_code(), ErrorCode::Unavailable);
    assert_eq!(batch_error.connect_code(), ErrorCode::Unavailable);
    assert_eq!(
        releashd::test_support::integration::transport::classified_error(error).code,
        connectrpc::ErrorCode::Unavailable
    );
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id
        )
        .await
        .unwrap(),
        records
    );
}

#[tokio::test]
pub async fn test_provider停止_完了済みworkflowと単独sessionはプロセスliveでも行が緑になる() {
    use crate::usecase_workflow_execution_progress::workflow_host_tests::runtime_effect_tests::sequential_runtime_effect_fixture;
    use crate::usecase_workflow_execution_progress::workflow_host_tests::EFFECT_WORKTREE_PATH;

    use releashd::test_support::integration::workspace::WorkspaceNodeStatus;
    use releashd::test_support::integration::workspace::WorkspaceNodeStatusClassification;

    async fn node_signals(
        store: &Arc<LocalEventStore>,
        tree_id: &str,
        node_id: &str,
    ) -> (
        NodeExecutionStatus,
        releashd::test_support::integration::workflow::NodeCompletionSignalState,
    ) {
        let backend =
            releashd::test_support::integration::workflow::FactLogReadBackend::Live(store.clone());
        let folded =
            releashd::test_support::integration::workflow::fold_tree_from(&backend, tree_id)
                .await
                .unwrap()
                .unwrap();
        let node = folded
            .aggregate
            .node_executions
            .iter()
            .find(|node| node.id == node_id)
            .unwrap();
        (node.status, node.completion_signals)
    }

    struct LiveSessionProcess;

    impl releashd::test_support::integration::workflow::NodeProcessReader for LiveSessionProcess {
        fn presence(
            &self,
            _workspace: &str,
            _node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
            _kind: NodeKindName,
            _session_id: Option<&str>,
        ) -> Result<
            releashd::test_support::integration::workflow::NodeProcessPresence,
            releashd::test_support::integration::workflow::WorkflowError,
        > {
            Ok(releashd::test_support::integration::workflow::NodeProcessPresence::Live)
        }
    }

    // Given
    let fixture = sequential_runtime_effect_fixture().await;
    let workflow_stop = ProviderExecutionTreeStopCommand {
        conversation_after_stop:
            releashd::test_support::integration::sessions::conversation_after_stop(
                &fixture.first_agent_session_id,
            ),
        tree_id: fixture.execution_id.clone(),
        node_execution_id: fixture.first_node_execution_id.clone(),
        binding_id: "binding-completed-workflow".to_string(),
    };
    let recorded = fixture
        .control_plane
        .record_provider_stop(workflow_stop.clone(), &[])
        .await
        .unwrap();
    fixture
        .control_plane
        .advance_after_provider_stop(recorded)
        .await
        .unwrap();
    fixture
        .host
        .runtime
        .submit_output(SubmitOutputCommand {
            node_execution_id: fixture.first_node_execution_id.clone(),
            artifact: None,
        })
        .await
        .unwrap();
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &fixture.execution_id,
    )
    .await
    .unwrap();
    let workflow_meta = &records
        .iter()
        .find(|record| record.meta.node_execution_id == fixture.first_node_execution_id.as_str())
        .unwrap()
        .meta;
    releashd::test_support::integration::workflow::append_single_fact(
        &fixture.store,
        workflow_meta,
        &NodeFact::AgentActivityObserved(
            releashd::test_support::integration::workflow::AgentActivityObservedFact {
                activity:
                    releashd::test_support::integration::workflow::AgentSessionActivity::Working,
            },
        ),
        (current_timestamp() * 1000.0) as i64,
    )
    .await
    .unwrap();

    let standalone_id = "agent-session-00000000000000000000000000000002";
    LocalAgentSessionRepository::new(fixture.store.clone())
        .create(
            AgentSession::create(
                standalone_id,
                WorkspaceIdentity::new(EFFECT_WORKTREE_PATH),
                EFFECT_WORKTREE_PATH,
                ProviderKind::Codex,
                Default::default(),
                AgentSessionTreeLocation::session_tree_root(standalone_id).unwrap(),
            )
            .unwrap(),
            "create-completed-stop",
        )
        .await
        .unwrap();
    fixture
        .host
        .progress
        .test_register_started_execution_tree(standalone_id)
        .await
        .unwrap();
    let standalone_records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        standalone_id,
    )
    .await
    .unwrap();
    let standalone_meta = &standalone_records
        .iter()
        .find(|record| record.meta.node_execution_id == standalone_id)
        .unwrap()
        .meta;
    releashd::test_support::integration::workflow::append_single_fact(
        &fixture.store,
        standalone_meta,
        &NodeFact::AgentActivityObserved(
            releashd::test_support::integration::workflow::AgentActivityObservedFact {
                activity:
                    releashd::test_support::integration::workflow::AgentSessionActivity::Working,
            },
        ),
        (current_timestamp() * 1000.0) as i64,
    )
    .await
    .unwrap();
    let mut repository = SqliteWorkspaceTreeRepository::new(
        fixture.store.clone(),
        std::sync::Arc::new(FailureRecordStore::default()),
    );
    Arc::get_mut(&mut repository).unwrap().processes = Some(Arc::new(LiveSessionProcess));
    let standalone_node_id = standalone_id.to_string();
    for node_id in [&fixture.first_node_execution_id, &standalone_node_id] {
        let node = releashd::test_support::integration::workspace::node_for_execution(
            &*repository,
            &releashd::test_support::integration::workspace::WorkspaceIdentity::new(
                EFFECT_WORKTREE_PATH,
            ),
            node_id,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            node.status_classification,
            WorkspaceNodeStatusClassification::Active
        );
        assert_eq!(
            node.process_presence,
            releashd::test_support::integration::workflow::NodeProcessPresence::Live
        );
        assert_eq!(node.status, WorkspaceNodeStatus::Completed);
    }

    let workflow_before = node_signals(
        &fixture.store,
        &fixture.execution_id,
        &fixture.first_node_execution_id,
    )
    .await;
    let standalone_before = node_signals(&fixture.store, standalone_id, standalone_id).await;

    // When
    let recorded = fixture
        .control_plane
        .record_provider_stop(workflow_stop, &[])
        .await
        .unwrap();
    fixture
        .control_plane
        .advance_after_provider_stop(recorded)
        .await
        .unwrap();
    let recorded = fixture
        .control_plane
        .record_provider_stop(
            ProviderExecutionTreeStopCommand {
                conversation_after_stop:
                    releashd::test_support::integration::sessions::conversation_after_stop(
                        standalone_id,
                    ),
                tree_id: standalone_id.to_string(),
                node_execution_id: standalone_id.to_string(),
                binding_id: "binding-completed-standalone".to_string(),
            },
            &[],
        )
        .await
        .unwrap();
    fixture
        .control_plane
        .advance_after_provider_stop(recorded)
        .await
        .unwrap();

    // Then
    for node_id in [&fixture.first_node_execution_id, &standalone_node_id] {
        let node = releashd::test_support::integration::workspace::node_for_execution(
            &*repository,
            &releashd::test_support::integration::workspace::WorkspaceIdentity::new(
                EFFECT_WORKTREE_PATH,
            ),
            node_id,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            node.status_classification,
            WorkspaceNodeStatusClassification::Idle
        );
        assert_eq!(
            node.process_presence,
            releashd::test_support::integration::workflow::NodeProcessPresence::Live
        );
        assert_eq!(node.status, WorkspaceNodeStatus::Completed);
    }
    assert_eq!(
        node_signals(
            &fixture.store,
            &fixture.execution_id,
            &fixture.first_node_execution_id,
        )
        .await,
        workflow_before
    );
    assert_eq!(
        node_signals(&fixture.store, standalone_id, standalone_id).await,
        standalone_before
    );
}

#[tokio::test]
pub async fn test_command完了監視_起動元の期限後も完了を反映して監視を外す() {
    use releashd::test_support::integration::platform::OperationStopped;
    use std::time::Duration;
    use std::time::Instant;
    // Given
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let cwd = fixture._directory.path().to_str().unwrap();
    let snapshot = fixture
        .persist_started("  main: {command: {run: 'true'}}", cwd)
        .await;
    let mut input = command_input(&snapshot);
    let mut release = command_gate(fixture._directory.path());
    input.launch.command = "read -r line < release && printf done".into();
    let id = input.launch.node_execution_id.to_string().clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    let context = releashd::test_support::integration::platform::ingress(Some(deadline), async {
        input.start(&fixture.host.progress).await.unwrap();
        releashd::test_support::integration::platform::current()
    })
    .await
    .unwrap();
    assert!(fixture
        .host
        .progress
        .test_command_completion_observers()
        .lock()
        .await
        .contains_key(id.as_str()));
    // When
    tokio::time::pause();
    tokio::time::advance(
        deadline.saturating_duration_since(tokio::time::Instant::now().into_std()),
    )
    .await;
    assert_eq!(
        context.check(tokio::time::Instant::now().into_std()),
        Err(OperationStopped::Expired)
    );
    tokio::time::resume();
    std::io::Write::write_all(&mut release, b"go\n").unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if !fixture
                .host
                .progress
                .test_command_completion_observers()
                .lock()
                .await
                .contains_key(id.as_str())
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("waiting for command completion observer removal, observer still registered");
    // Then
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    assert!(records
        .iter()
        .any(|record| record.meta.node_execution_id == id.as_str()
            && matches!(
                record.fact,
                releashd::test_support::integration::workflow::NodeFact::ProcessExited(_)
            )));
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &snapshot.id,
    )
    .await
    .unwrap()
    .unwrap();
    let node = folded
        .aggregate
        .node_executions
        .iter()
        .find(|node| node.id == id.as_str())
        .unwrap();
    assert_eq!(node.status, NodeExecutionStatus::Completed);
    assert!(fixture
        .host
        .progress
        .test_command_completion_observers()
        .lock()
        .await
        .is_empty());
}
pub(crate) mod command_env_tests {

    use releashd::test_support::integration::workflow::{
        CommandExit, CommandLaunch, CommandProcessService, ExecutionTreeId, NodeExecutionId,
        WorkflowError, WorkflowNodeProcesses,
    };

    #[tokio::test]
    pub async fn test_command_env_yaml定義と束縛から子processへstringとjsonを渡す() {
        // Given
        let workflow = releashd::test_support::integration::workflow::parse_workflow_yaml(
            r#"name: env-runtime
description: env runtime
nodes:
  main:
    input:
      - document
      - metadata
    command:
      run: 'printf "%s\n" "$DOC" "$META" "$COUNT" "$RELEASH_WORKFLOW_EXECUTION_ID" "$RELEASH_NODE_EXECUTION_ID" "$RELEASH_WORKTREE_PATH" "$HOME" "${RELEASH_SESSION_ID+x}" "$PATH" "$RELEASH_DATA_DIR"; command -v releash'
      env:
        PATH: document
        DOC: document
        META: metadata
        COUNT: metadata.count
"#,
        )
        .unwrap();
        let command = workflow.entry_node().unwrap().command_spec().unwrap();
        let bindings = vec![
            (
                "document".to_string(),
                releashd::test_support::integration::workflow::WorkflowValue::String(
                    "plain document".to_string(),
                ),
            ),
            (
                "metadata".to_string(),
                releashd::test_support::integration::workflow::workflow_value_from_json(
                    serde_json::json!({"count": 2, "ready": true}),
                ),
            ),
        ];
        let definition_env =
            releashd::test_support::integration::workflow::resolve_command_environment(
                &command.env,
                &bindings,
            )
            .unwrap();
        let cwd = tempfile::TempDir::new().unwrap();
        let input = CommandLaunch {
            execution_tree_id: ExecutionTreeId::new("00000000-0000-4000-8000-000000000001")
                .unwrap(),
            node_execution_id: NodeExecutionId::new("node-execution-1".into()).unwrap(),
            worktree_path: cwd.path().to_string_lossy().into_owned(),
            command: command.run.clone(),
            definition_env,
        };

        let data_dir = cwd.path().join("server");
        let processes = WorkflowNodeProcesses::new(data_dir.clone(), None);
        // When
        processes.start(&input).unwrap();
        let CommandExit::Exited(output) = processes.wait_exit(&input.node_execution_id).await
        else {
            panic!("Command did not exit");
        };

        // Then
        assert_eq!(output.exit_code, 0);
        let home = std::env::var_os("HOME").unwrap_or_default();
        let home = home.to_string_lossy();
        let session_set = if std::env::var_os("RELEASH_SESSION_ID").is_some() {
            "x"
        } else {
            ""
        };
        let bin = data_dir.join("bin");
        let path = match std::env::var("PATH") {
            Ok(path) if !path.is_empty() => format!("{}:{path}", bin.display()),
            _ => bin.display().to_string(),
        };
        let inherited = std::env::var("RELEASH_DATA_DIR").unwrap_or_default();
        assert_eq!(
            output.stdout,
            format!(
                "plain document\n{{\"count\":2,\"ready\":true}}\n2\n{}\n{}\n{}\n{home}\n{session_set}\n{path}\n{inherited}\n{}\n",
                input.execution_tree_id, input.node_execution_id, input.worktree_path, bin.join("releash").display()
            )
        );
    }

    #[tokio::test]
    async fn test_command起動_作業場所のブランチに指定したbaseを渡す() {
        // Given
        let (dir, repo) = crate::test_support_git::create_test_repo();
        let head = crate::test_support_git::create_initial_commit(&repo);
        repo.branch("target", &repo.find_commit(head).unwrap(), false)
            .unwrap();
        let path = dir.path().to_str().unwrap();
        releashd::test_support::integration::repository::set_branch_base_override(
            path,
            repo.head().unwrap().shorthand().unwrap(),
            Some("target"),
        )
        .unwrap();
        let processes = WorkflowNodeProcesses::new(dir.path().join("server"), None);
        let input = CommandLaunch {
            execution_tree_id: ExecutionTreeId::new("00000000-0000-4000-8000-000000000001")
                .unwrap(),
            node_execution_id: NodeExecutionId::new("node".into()).unwrap(),
            worktree_path: path.into(),
            command: r#"printf '%s' "$RELEASH_BASE_BRANCH""#.into(),
            definition_env: Default::default(),
        };
        // When
        processes.start(&input).unwrap();
        let exit = processes.wait_exit(&input.node_execution_id).await;
        // Then
        assert!(
            matches!(exit,CommandExit::Exited(output) if output.exit_code == 0 && output.stdout == "target")
        );
    }

    #[tokio::test]
    async fn test_command起動_detachedではbaseを追加せず起動する() {
        // Given
        let (dir, repo) = crate::test_support_git::create_test_repo();
        let head = crate::test_support_git::create_initial_commit(&repo);
        repo.set_head_detached(head).unwrap();
        let processes = WorkflowNodeProcesses::new(dir.path().join("server"), None);
        let input = CommandLaunch {
            execution_tree_id: ExecutionTreeId::new("00000000-0000-4000-8000-000000000001")
                .unwrap(),
            node_execution_id: NodeExecutionId::new("node".into()).unwrap(),
            worktree_path: dir.path().to_string_lossy().into_owned(),
            command: r#"if [ "${RELEASH_BASE_BRANCH+x}" = x ]; then printf 'present:%s' "$RELEASH_BASE_BRANCH"; else printf 'absent'; fi"#.into(),
            definition_env: Default::default(),
        };
        let inherited = std::env::var_os("RELEASH_BASE_BRANCH");
        // When
        processes.start(&input).unwrap();
        let exit = processes.wait_exit(&input.node_execution_id).await;
        // Then
        let CommandExit::Exited(output) = exit else {
            panic!("Command did not exit")
        };
        assert_eq!(output.exit_code, 0);
        match inherited {
            None => assert_eq!(output.stdout, "absent"),
            Some(value) => assert_eq!(
                output.stdout,
                format!("present:{}", value.to_string_lossy())
            ),
        }
    }

    #[test]
    fn test_command起動_baseの読み取り中止を準備失敗として返す() {
        use releashd::test_support::integration::platform::{
            sync_scope, OperationContext, TechnicalFailureNature,
        };
        use releashd::test_support::integration::workflow::WorkflowTechnicalFailure;
        // Given
        let (dir, _repo) = crate::test_support_git::create_test_repo();
        let processes = WorkflowNodeProcesses::new(dir.path().join("server"), None);
        let input = CommandLaunch {
            execution_tree_id: ExecutionTreeId::new("00000000-0000-4000-8000-000000000001")
                .unwrap(),
            node_execution_id: NodeExecutionId::new("node".into()).unwrap(),
            worktree_path: dir.path().to_string_lossy().into_owned(),
            command: "true".into(),
            definition_env: Default::default(),
        };
        let token = tokio_util::sync::CancellationToken::new();
        token.cancel();
        let context = OperationContext::new(None, std::sync::Arc::new(token));
        // When
        let error = sync_scope(context, || processes.start(&input)).unwrap_err();
        // Then
        assert!(matches!(
            &error,
            WorkflowError::Technical(WorkflowTechnicalFailure::Failure(failure))
                if failure.nature == TechnicalFailureNature::Cancelled
        ));
        assert!(error.to_string().starts_with("failed to prepare command: "));
    }

    #[test]
    fn test_command起動_wrapperを作れないときは準備失敗を返す() {
        // Given
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bin"), "").unwrap();
        let processes = WorkflowNodeProcesses::new(dir.path().into(), None);
        let input = CommandLaunch {
            execution_tree_id: ExecutionTreeId::new("00000000-0000-4000-8000-000000000001")
                .unwrap(),
            node_execution_id: NodeExecutionId::new("node-execution-1".into()).unwrap(),
            worktree_path: dir.path().to_string_lossy().into_owned(),
            command: "true".into(),
            definition_env: Default::default(),
        };
        // When
        let error = processes.start(&input).unwrap_err();
        // Then
        assert!(matches!(error, WorkflowError::Technical(_)));
        assert!(error
            .to_string()
            .starts_with("failed to prepare command: failed to create alias bin dir"));
    }
}
pub(crate) mod workflow_host_tests {
    use super::{RecordingWorkflowAgentSessions, EFFECT_AGENT_SESSION_ID};
    use crate::usecase_workflow_execution_progress_test_helpers::record_workflow_execution_broadcasts;
    use crate::usecase_workflow_execution_progress_test_helpers::take_workflow_execution_broadcasts;
    use releashd::test_support::integration::persistence::FaultInjector;
    use releashd::test_support::integration::persistence::LocalEventStore;
    use releashd::test_support::integration::persistence::LocalEventStoreConfig;
    use releashd::test_support::integration::persistence::NewNodeEventRow;
    use releashd::test_support::integration::platform::LoadStreamRequest;
    use releashd::test_support::integration::platform::StreamId;
    use releashd::test_support::integration::providers::ProviderKind;
    use releashd::test_support::integration::providers::ProviderLifecycleEvent;
    use releashd::test_support::integration::providers::ProviderLifecycleScope;
    use releashd::test_support::integration::providers::ScopedProviderLifecycleEvent;
    use releashd::test_support::integration::repository::LocalEventTransactionRepository;
    use releashd::test_support::integration::sessions::AgentSession;
    use releashd::test_support::integration::sessions::AgentSessionRepository;
    use releashd::test_support::integration::sessions::AgentSessionTreeLocation;
    use releashd::test_support::integration::sessions::LocalAgentSessionRepository;
    use releashd::test_support::integration::workflow::current_timestamp;
    use releashd::test_support::integration::workflow::CommandOutput;
    use releashd::test_support::integration::workflow::ExecutionParentRef;
    use releashd::test_support::integration::workflow::ExecutionTreeLaunch;
    use releashd::test_support::integration::workflow::ManagedWorktreeService;
    use releashd::test_support::integration::workflow::NodeExecutionStatus;
    use releashd::test_support::integration::workflow::NodeKindName;
    use releashd::test_support::integration::workflow::NodeSessionService;
    use releashd::test_support::integration::workflow::RuntimeExecutionState;
    use releashd::test_support::integration::workflow::WorkflowDefinitionContent;
    use releashd::test_support::integration::workflow::WorkflowRuntimeDependencies;
    use releashd::test_support::integration::workflow::{
        prepared_session, NodeSessionLaunch, PreparedNodeSession, SessionContinuation,
    };

    use releashd::test_support::integration::workspace::SqliteWorkspaceTreeRepository;
    use std::sync::Arc;

    use releashd::test_support::integration::workflow::definition_SessionPrompts as SessionPrompts;
    use releashd::test_support::integration::workflow::NodeDefinition;
    use releashd::test_support::integration::workflow::NodeFact;
    use releashd::test_support::integration::workflow::NodeFactMeta;
    use releashd::test_support::integration::workflow::NodeKind;
    use releashd::test_support::integration::workflow::SequenceSpec;
    use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;
    use releashd::test_support::integration::workflow::SessionSpec;
    use releashd::test_support::integration::workflow::StartedFact;
    use releashd::test_support::integration::workflow::TreeRootFact;

    use releashd::test_support::integration::platform::FailureRecordStore;
    use releashd::test_support::integration::providers::ProviderExecutionTreeStopCommand;
    use releashd::test_support::integration::workflow::ApprovalCommand;
    use releashd::test_support::integration::workflow::SubmitOutputCommand;
    use releashd::test_support::integration::workflow::WorkflowControlPlaneUsecase;
    use releashd::test_support::integration::workflow::WorkflowError;
    use releashd::test_support::integration::workspace::WorkspaceIdentity;
    use releashd::test_support::integration::workspace::WorkspaceNodeStatusClassification;

    pub(crate) const EFFECT_WORKTREE_PATH: &str = "/repo/effect-test";
    const EFFECT_NODE_NAME: &str = "agent";

    struct UnusedWorktreeResolver;

    pub(crate) use crate::workflow_execution_test_services::AcceptingWorktreeResolver;

    #[async_trait::async_trait]
    impl ManagedWorktreeService for UnusedWorktreeResolver {
        async fn resolve(
            &self,
            _worktree_path: &str,
        ) -> Result<releashd::test_support::integration::workflow::ManagedWorktree, WorkflowError>
        {
            Err(WorkflowError::Validation(
                "unused in startup recovery".to_string(),
            ))
        }
        async fn has_repository_layer(
            &self,
            _: &releashd::test_support::integration::workflow::ManagedWorktree,
        ) -> Result<bool, releashd::test_support::integration::workflow::WorkflowError> {
            Ok(false)
        }
    }

    struct FailingWorkflowAgentSessions;

    #[tokio::test]
    pub async fn test_command完了_承認要求ありなら承認後に完了し省略時は自動完了する() {
        // Given
        for (parent, require_approval) in [
            ("", false),
            (
                "  main:\n    sequence: {children: [{run: {next: exit}}]}\n",
                false,
            ),
            (
                "  main:\n    sequence: {children: [{run: {approval: true, next: exit}}]}\n",
                true,
            ),
        ] {
            for exit_code in [0, 7] {
                let directory = tempfile::tempdir().unwrap();
                let store = LocalEventStore::open(LocalEventStoreConfig::production(
                    directory.path().to_path_buf(),
                    std::sync::Arc::new(
                        releashd::test_support::integration::platform::RetryLimiter::new(),
                    ),
                ))
                .unwrap();
                let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(
                    Some(store.clone()),
                );
                let host = Arc::new(crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(), app.clone(), Arc::new(FailingWorkflowAgentSessions), Arc::new(crate::usecase_workflow_execution_progress_test_helpers::TestWorktrees::default()), Arc::new(AcceptingWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(directory.path().into(), None)),
            ));
                let node_name = if parent.is_empty() { "main" } else { "run" };
                let workflow = releashd::test_support::integration::workflow::parse_workflow_yaml(&format!(
                    "name: command-completion\ndescription: test\nnodes:\n{parent}  {node_name}:\n    command: {{run: 'true'}}\n"
                ))
                .unwrap();
                let worktree_path = directory.path().to_string_lossy().into_owned();
                let started =
                    releashd::test_support::integration::workflow::persist_started_workflow(
                        &store,
                        workflow,
                        &worktree_path,
                        worktree_path.clone(),
                    )
                    .await;
                let execution_id = started.id.clone();
                let node = started
                    .node_executions
                    .iter()
                    .find(|node| node.node_name == node_name)
                    .unwrap();
                assert_eq!(node.status, NodeExecutionStatus::Running);
                let node_execution_id = node.id.clone();
                let input = super::TestCommand::new(node, &worktree_path, "true");
                let mut broadcasts = record_workflow_execution_broadcasts(&app);

                // When
                input
                    .commit_output(
                        &host.progress,
                        CommandOutput {
                            stdout_value: None,
                            exit_code,
                            stdout: "command finished".to_string(),
                            stderr: String::new(),
                            duration_ms: 10,
                        },
                    )
                    .await
                    .unwrap();

                // Then
                let records = releashd::test_support::integration::workflow::read_tree_records(
                    &store,
                    &execution_id,
                )
                .await
                .unwrap();
                assert!(records.iter().any(|record| matches!(
                    &record.fact,
                    NodeFact::ArtifactProduced(fact) if record.meta.node_execution_id == node_execution_id && fact.value.get("stdout").and_then(|v| v.as_str()) == Some("command finished") && fact.value.get("ok").and_then(|v| v.as_bool()) == Some(exit_code == 0)
                )));
                assert!(!records
                    .iter()
                    .any(|record| matches!(record.fact, NodeFact::ApprovalGranted(_))));
                assert!(!take_workflow_execution_broadcasts(&mut broadcasts).is_empty());
                let snapshot = host
                    .progress
                    .test_load_execution(&execution_id)
                    .await
                    .unwrap();
                let expected = if require_approval {
                    NodeExecutionStatus::WaitingApproval
                } else {
                    NodeExecutionStatus::Completed
                };
                assert_eq!(
                    snapshot
                        .node_executions
                        .iter()
                        .find(|node| node.id == node_execution_id)
                        .unwrap()
                        .status,
                    expected
                );
                if require_approval {
                    let snapshot = host
                        .progress
                        .test_load_execution(&execution_id)
                        .await
                        .unwrap();
                    assert_eq!(
                        snapshot
                            .node_executions
                            .iter()
                            .find(|node| node.id == node_execution_id)
                            .unwrap()
                            .status,
                        NodeExecutionStatus::WaitingApproval
                    );
                    assert_ne!(*snapshot.state(), RuntimeExecutionState::Completed);
                    host.control_plane
                        .clone()
                        .resolve_approval(ApprovalCommand {
                            execution_id: execution_id.clone(),
                            node_name: node_name.to_string(),
                            node_execution_id: Some(node_execution_id.clone()),
                            comment: None,
                        })
                        .await
                        .unwrap();
                    let records = releashd::test_support::integration::workflow::read_tree_records(
                        &store,
                        &execution_id,
                    )
                    .await
                    .unwrap();
                    assert!(records
                        .iter()
                        .any(|record| record.meta.node_execution_id == node_execution_id
                            && matches!(record.fact, NodeFact::ApprovalGranted(_))));
                }
                let completed = host
                    .progress
                    .test_load_execution(&execution_id)
                    .await
                    .unwrap();
                assert_eq!(*completed.state(), RuntimeExecutionState::Completed);
                assert!(completed
                    .node_executions
                    .iter()
                    .all(|node| node.status == NodeExecutionStatus::Completed));
                let folded = releashd::test_support::integration::workflow::fold_tree_from(
                    &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                        store.clone(),
                    ),
                    &execution_id,
                )
                .await
                .unwrap()
                .unwrap();
                let replayed = folded.aggregate.node_execution(&node_execution_id).unwrap();
                assert_eq!(replayed.status, NodeExecutionStatus::Completed);
                assert_eq!(
                    replayed
                        .artifact
                        .as_ref()
                        .unwrap()
                        .get("ok")
                        .unwrap()
                        .as_bool()
                        .unwrap(),
                    exit_code == 0
                );
                assert_eq!(
                    replayed
                        .artifact
                        .as_ref()
                        .unwrap()
                        .get("exit_code")
                        .unwrap()
                        .as_i64()
                        .unwrap(),
                    i64::from(exit_code)
                );
                assert_eq!(*folded.aggregate.state(), RuntimeExecutionState::Completed);
            }
        }
    }

    #[tokio::test]
    pub async fn test_command完了_追記結果不明でもdurableな完了へliveとactiveを収束する() {
        // Given
        for durable in [false, true] {
            let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
            let started = fixture
                .persist_started("  main: {command: {run: 'true'}}\n", "/repo")
                .await;
            let execution_id = &started.id;
            let node = &started.node_executions[0];
            fixture
                .host
                .progress
                .test_register_started_execution_tree(execution_id)
                .await
                .unwrap();
            let input = super::TestCommand::new(node, "/repo", "true");
            if durable {
                fixture.store.fault_injector().arm_drop_reply();
            } else {
                fixture.store.close_write_queue_for_tests();
            }

            // When
            let operation = input.clone().commit_output(
                &fixture.host.progress,
                CommandOutput {
                    stdout_value: None,
                    exit_code: 0,
                    stdout: "done".into(),
                    stderr: String::new(),
                    duration_ms: 1,
                },
            );
            if durable {
                tokio::time::timeout(std::time::Duration::from_secs(5), operation)
                    .await
                    .expect("waiting for durable commit readback, operation still pending")
                    .unwrap();
            } else {
                let mut operation = Box::pin(operation);
                crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
                    operation.as_mut(),
                    || {
                        fixture
                            .host
                            .failures
                            .records(execution_id.as_str())
                            .iter()
                            .any(|failure| failure.record.active && failure.record.count >= 2)
                    },
                )
                .await;
            }
            // Then
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                execution_id,
            )
            .await
            .unwrap();
            assert_eq!(
                records
                    .iter()
                    .filter(|record| matches!(record.fact, NodeFact::ExecutionCompleted))
                    .count(),
                usize::from(durable)
            );
            let expected_state = if durable {
                RuntimeExecutionState::Completed
            } else {
                RuntimeExecutionState::Running
            };
            let current = fixture
                .host
                .progress
                .test_load_execution(execution_id)
                .await
                .unwrap();
            assert_eq!(*current.state(), expected_state);
            let folded = releashd::test_support::integration::workflow::fold_tree_from(
                &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                    fixture.store.clone(),
                ),
                execution_id,
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(folded.aggregate.state(), &expected_state);
            if durable {
                assert!(!fixture.host.progress.test_is_current_command(&input).await);
                input
                    .commit_output(
                        &fixture.host.progress,
                        CommandOutput {
                            stdout_value: None,
                            exit_code: 0,
                            stdout: "duplicate".into(),
                            stderr: String::new(),
                            duration_ms: 1,
                        },
                    )
                    .await
                    .unwrap();
                assert_eq!(
                    releashd::test_support::integration::workflow::read_tree_records(
                        &fixture.store,
                        execution_id
                    )
                    .await
                    .unwrap(),
                    records
                );
            }
        }
    }

    #[tokio::test]
    pub async fn test_承認完了_追記結果不明でもcanonicalな状態へliveとactiveを収束する() {
        // Given
        for durable in [false, true] {
            let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
            let started = fixture
                .persist_started(
                    "  main: {sequence: {children: [{review: {approval: true, next: exit}}]}}\n  review: {session: {provider: claude}}\n",
                    "/repo",
                )
                .await;
            let execution_id = &started.id;
            let node = &started.node_executions[1];
            use crate::usecase_workflow_execution_progress::{facts, stopped, stored_meta};
            let meta = stored_meta(&fixture.store, execution_id, node.id.as_str()).await;
            for (meta, fact) in [
                (
                    meta.clone(),
                    facts::NodeFact::SubmitReceived(facts::SubmitReceivedFact { request_id: None }),
                ),
                (meta, stopped()),
            ] {
                facts::append_single_fact(
                    &fixture.store,
                    &meta,
                    &fact,
                    (current_timestamp() * 1000.0) as i64,
                )
                .await
                .unwrap();
            }
            fixture
                .host
                .progress
                .test_register_started_execution_tree(execution_id)
                .await
                .unwrap();
            let before = fixture
                .host
                .progress
                .test_load_execution(execution_id)
                .await
                .unwrap();
            assert_eq!(*before.state(), RuntimeExecutionState::Running);
            assert_eq!(
                before.node_executions[1].status,
                NodeExecutionStatus::WaitingApproval
            );
            let host = &fixture.host;
            if durable {
                fixture.store.fault_injector().arm_drop_reply();
            } else {
                fixture.store.close_write_queue_for_tests();
            }

            // When
            let control_plane = host.control_plane.clone();
            let operation = control_plane.resolve_approval(ApprovalCommand {
                execution_id: execution_id.clone(),
                node_name: node.node_name.clone(),
                node_execution_id: Some(node.id.clone()),
                comment: None,
            });
            if durable {
                tokio::time::timeout(std::time::Duration::from_secs(5), operation)
                    .await
                    .expect("waiting for durable commit readback, operation still pending")
                    .unwrap();
            } else {
                let mut operation = Box::pin(operation);
                crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
                    operation.as_mut(),
                    || {
                        fixture
                            .host
                            .failures
                            .records(execution_id.as_str())
                            .iter()
                            .any(|failure| failure.record.active && failure.record.count >= 2)
                    },
                )
                .await;
            }
            // Then
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                execution_id,
            )
            .await
            .unwrap();
            assert_eq!(
                records
                    .iter()
                    .filter(|record| matches!(record.fact, NodeFact::ApprovalGranted(_)))
                    .count(),
                usize::from(durable)
            );
            assert_eq!(
                records
                    .iter()
                    .filter(|record| matches!(record.fact, NodeFact::ExecutionCompleted))
                    .count(),
                usize::from(durable)
            );
            let expected_state = if durable {
                RuntimeExecutionState::Completed
            } else {
                RuntimeExecutionState::Running
            };
            let current = fixture
                .host
                .progress
                .test_load_execution(execution_id)
                .await
                .unwrap();
            assert_eq!(*current.state(), expected_state);
            assert_eq!(
                current.node_executions[1].status,
                if durable {
                    NodeExecutionStatus::Completed
                } else {
                    NodeExecutionStatus::WaitingApproval
                }
            );
            let folded = releashd::test_support::integration::workflow::fold_tree_from(
                &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                    fixture.store.clone(),
                ),
                execution_id,
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(folded.aggregate.state(), &expected_state);
        }
    }

    #[tokio::test]
    pub async fn test_command_env_未束縛inputではprocessを起動せずnode_failureにする() {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
            store.clone(),
        ));
        let host = crate::workflow_execution_progress_fixture::ProgressFixture::new(
            directory.path(),
            app.clone(),
            Arc::new(FailingWorkflowAgentSessions),
            Arc::new(
                crate::usecase_workflow_execution_progress_test_helpers::TestWorktrees::default(),
            ),
            Arc::new(AcceptingWorktreeResolver),
            Arc::new(
                releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(
                    directory.path().into(),
                    None,
                ),
            ),
        );
        let workflow = releashd::test_support::integration::workflow::parse_workflow_yaml(
            r#"name: missing-command-env
description: missing command env
nodes:
  main:
    input:
      - document
    command:
      run: 'printf spawned > command-spawned.marker'
      env:
        DOCUMENT: document
"#,
        )
        .unwrap();

        // When
        let execution_id = host
            .start(workflow, &directory.path().to_string_lossy(), None)
            .await
            .unwrap();

        // Then
        assert!(!directory.path().join("command-spawned.marker").exists());
        crate::usecase_workflow_execution_progress_test_helpers::wait_startup_retries(&host).await;
        let snapshot = host
            .progress
            .test_load_execution(&execution_id)
            .await
            .unwrap();
        assert_eq!(snapshot.node_executions.len(), 1);
        assert_eq!(
            snapshot.node_executions.last().unwrap().status,
            NodeExecutionStatus::Running
        );
        let records =
            releashd::test_support::integration::workflow::read_tree_records(&store, &execution_id)
                .await
                .unwrap();
        assert!(records.iter().any(|record| matches!(
            &record.fact,
            NodeFact::RuntimeFailureObserved(fact) if !fact.reason.is_empty()
        )));
        assert!(!records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::CommandSpawned(_))));
        let restored = releashd::test_support::integration::workflow::fold_tree_from(
            &releashd::test_support::integration::workflow::FactLogReadBackend::Live(store),
            &execution_id,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            restored.aggregate.node_executions.last().unwrap().status,
            NodeExecutionStatus::Running
        );
        assert!(restored.aggregate.can_retry_node(
            restored.aggregate.node_executions.last().unwrap(),
            releashd::test_support::integration::workflow::NodeProcessPresence::ConfirmedAbsent
        ));
    }

    #[tokio::test]
    pub async fn test_command_env_nulによるspawn失敗を既存node_failureにする() {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
            store.clone(),
        ));
        let host = crate::workflow_execution_progress_fixture::ProgressFixture::new(
            directory.path(),
            app.clone(),
            Arc::new(FailingWorkflowAgentSessions),
            Arc::new(
                crate::usecase_workflow_execution_progress_test_helpers::TestWorktrees::default(),
            ),
            Arc::new(AcceptingWorktreeResolver),
            Arc::new(
                releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(
                    directory.path().into(),
                    None,
                ),
            ),
        );
        let workflow = releashd::test_support::integration::workflow::parse_workflow_yaml(
            r#"name: nul-command-env
description: nul command env
nodes:
  main:
    sequence:
      children:
        - run:
            next: exit
            inputs:
              document: request
  run:
    input:
      - document
    command:
      run: 'printf spawned > command-spawned.marker'
      env:
        DOCUMENT: document
"#,
        )
        .unwrap();

        // When
        let execution_id = host
            .start(
                workflow,
                &directory.path().to_string_lossy(),
                Some("before\0after".to_string()),
            )
            .await
            .unwrap();

        // Then
        assert!(!directory.path().join("command-spawned.marker").exists());
        let snapshot = host
            .progress
            .test_load_execution(&execution_id)
            .await
            .unwrap();
        assert_eq!(
            snapshot
                .node_executions
                .iter()
                .rev()
                .find(|node| node.node_name == "run")
                .map(|node| node.status),
            Some(NodeExecutionStatus::Running)
        );
        let records =
            releashd::test_support::integration::workflow::read_tree_records(&store, &execution_id)
                .await
                .unwrap();
        assert!(records.iter().any(|record| matches!(
            &record.fact,
            NodeFact::RuntimeFailureObserved(fact) if !fact.reason.is_empty()
        )));
        assert!(!records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::CommandSpawned(_))));
        let restored = releashd::test_support::integration::workflow::fold_tree_from(
            &releashd::test_support::integration::workflow::FactLogReadBackend::Live(store),
            &execution_id,
        )
        .await
        .unwrap()
        .unwrap();
        let failed = restored
            .aggregate
            .node_executions
            .iter()
            .rev()
            .find(|node| node.node_name == "run")
            .unwrap();
        assert_eq!(failed.status, NodeExecutionStatus::Running);
        assert!(restored.aggregate.can_retry_node(
            failed,
            releashd::test_support::integration::workflow::NodeProcessPresence::ConfirmedAbsent
        ));
    }

    #[async_trait::async_trait]
    impl NodeSessionService for FailingWorkflowAgentSessions {
        async fn has_recoverable_conversation(&self, _id: &str) -> Result<bool, WorkflowError> {
            Ok(true)
        }

        async fn prepare(
            &self,
            _: &NodeSessionLaunch,
        ) -> Result<PreparedNodeSession, WorkflowError> {
            Err(WorkflowError::AgentSessionRejected(
                "intentional prepare failure".to_string(),
            ))
        }

        async fn activate(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
            unreachable!()
        }

        async fn dispatch_continuation(
            &self,
            _: &SessionContinuation,
        ) -> Result<(), WorkflowError> {
            panic!("unexpected continuation")
        }

        async fn resume(
            &self,
            _node_session_id: &str,
            _node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
        ) -> Result<(), WorkflowError> {
            unreachable!()
        }

        async fn stop(
            &self,
            _node_session_id: &str,
            _node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
        ) -> Result<(), WorkflowError> {
            unreachable!()
        }

        async fn rollback(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
            unreachable!()
        }
    }

    pub(crate) mod runtime_effect_tests {
        use super::*;

        fn recording_agent_sessions(
            stop_calls: Arc<std::sync::Mutex<Vec<(String, String)>>>,
            provider_running_checks: Arc<std::sync::Mutex<Vec<(String, String)>>>,
            recovery_fails: Arc<std::sync::atomic::AtomicBool>,
            failing_agent_session_id: String,
        ) -> Arc<dyn NodeSessionService> {
            Arc::new(RecordingWorkflowAgentSessions {
                stop_calls,
                prepare_calls: Arc::new(std::sync::Mutex::new(Vec::new())),
                provider_running_checks,
                recovery_fails,
                failing_agent_session_id,
            })
        }

        struct StopDuringActivationWorkflowAgentSessions {
            control_plane: tokio::sync::Mutex<Option<Arc<WorkflowControlPlaneUsecase>>>,
            execution_id: std::sync::Mutex<Option<String>>,
            activation_count: std::sync::atomic::AtomicUsize,
            confirmation_count: std::sync::atomic::AtomicUsize,
        }

        #[async_trait::async_trait]
        impl NodeSessionService for StopDuringActivationWorkflowAgentSessions {
            async fn has_recoverable_conversation(&self, _id: &str) -> Result<bool, WorkflowError> {
                Ok(true)
            }

            async fn prepare(
                &self,
                launch: &NodeSessionLaunch,
            ) -> Result<PreparedNodeSession, WorkflowError> {
                *self.execution_id.lock().unwrap() = Some(launch.execution_tree_id().to_string());
                Ok(prepared_session(
                    launch,
                    EFFECT_AGENT_SESSION_ID.to_string(),
                ))
            }

            async fn activate(&self, prepared: &PreparedNodeSession) -> Result<(), WorkflowError> {
                let node_session_id = prepared.session_id();
                let node_execution_id = prepared.node_execution_id();
                self.activation_count
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let control_plane = self
                    .control_plane
                    .lock()
                    .await
                    .clone()
                    .expect("control plane is bound before activation");
                let execution_id = self
                    .execution_id
                    .lock()
                    .unwrap()
                    .clone()
                    .expect("execution id is recorded during prepare");
                async {
                    let recorded = control_plane
                        .record_provider_stop(
                            ProviderExecutionTreeStopCommand {
                                conversation_after_stop: releashd::test_support::integration::sessions::conversation_after_stop(node_session_id),
                                tree_id: execution_id,
                                node_execution_id: node_execution_id.to_string(),
                                binding_id: "binding-stop-during-activation".to_string(),
                            },
                            &[],
                        )
                        .await?;
                    control_plane.advance_after_provider_stop(recorded).await
                }
                .await
                .map_err(|error| {
                    WorkflowError::InvalidState(format!(
                        "provider Stop during activation was rejected: {error}"
                    ))
                })?;
                assert_eq!(
                    self.activation_count
                        .load(std::sync::atomic::Ordering::SeqCst),
                    1
                );
                self.confirmation_count
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }

            async fn dispatch_continuation(
                &self,
                _: &SessionContinuation,
            ) -> Result<(), WorkflowError> {
                panic!("unexpected continuation")
            }

            async fn resume(
                &self,
                _node_session_id: &str,
                _node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
            ) -> Result<(), WorkflowError> {
                Ok(())
            }

            async fn stop(
                &self,
                _node_session_id: &str,
                _node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
            ) -> Result<(), WorkflowError> {
                Ok(())
            }

            async fn rollback(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
                Ok(())
            }
        }

        #[derive(Debug, Clone, PartialEq, Eq)]
        enum RuntimeEffectCall {
            Activate {
                node_execution_id: String,
                agent_session_id: String,
            },
            Stop {
                node_execution_id: String,
                agent_session_id: String,
            },
        }

        struct OrderedWorkflowAgentSessions {
            calls: Arc<std::sync::Mutex<Vec<RuntimeEffectCall>>>,
        }

        #[async_trait::async_trait]
        impl NodeSessionService for OrderedWorkflowAgentSessions {
            async fn has_recoverable_conversation(&self, _id: &str) -> Result<bool, WorkflowError> {
                Ok(true)
            }

            async fn prepare(
                &self,
                launch: &NodeSessionLaunch,
            ) -> Result<PreparedNodeSession, WorkflowError> {
                Ok(prepared_session(
                    launch,
                    format!("agent-session-{}", launch.node_execution_id()),
                ))
            }

            async fn activate(&self, prepared: &PreparedNodeSession) -> Result<(), WorkflowError> {
                let node_session_id = prepared.session_id();
                let node_execution_id = prepared.node_execution_id();
                self.calls
                    .lock()
                    .unwrap()
                    .push(RuntimeEffectCall::Activate {
                        node_execution_id: node_execution_id.to_string(),
                        agent_session_id: node_session_id.to_string(),
                    });
                Ok(())
            }

            async fn dispatch_continuation(
                &self,
                _: &SessionContinuation,
            ) -> Result<(), WorkflowError> {
                panic!("unexpected continuation")
            }

            async fn resume(
                &self,
                _node_session_id: &str,
                _node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
            ) -> Result<(), WorkflowError> {
                Ok(())
            }

            async fn stop(
                &self,
                node_session_id: &str,
                node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
            ) -> Result<(), WorkflowError> {
                self.calls.lock().unwrap().push(RuntimeEffectCall::Stop {
                    node_execution_id: node_execution_id.to_string(),
                    agent_session_id: node_session_id.to_string(),
                });
                Ok(())
            }

            async fn rollback(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
                Ok(())
            }
        }

        struct NeverResolvingStopWorkflowAgentSessions;

        #[async_trait::async_trait]
        impl NodeSessionService for NeverResolvingStopWorkflowAgentSessions {
            async fn has_recoverable_conversation(&self, _id: &str) -> Result<bool, WorkflowError> {
                Ok(true)
            }

            async fn prepare(
                &self,
                launch: &NodeSessionLaunch,
            ) -> Result<PreparedNodeSession, WorkflowError> {
                Ok(prepared_session(
                    launch,
                    EFFECT_AGENT_SESSION_ID.to_string(),
                ))
            }

            async fn activate(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
                Ok(())
            }

            async fn dispatch_continuation(
                &self,
                _: &SessionContinuation,
            ) -> Result<(), WorkflowError> {
                panic!("unexpected continuation")
            }

            async fn resume(
                &self,
                _node_session_id: &str,
                _node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
            ) -> Result<(), WorkflowError> {
                Ok(())
            }

            async fn stop(
                &self,
                _node_session_id: &str,
                _node_execution_id: &releashd::test_support::integration::workflow::NodeExecutionId,
            ) -> Result<(), WorkflowError> {
                std::future::pending::<()>().await;
                unreachable!()
            }

            async fn rollback(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
                Ok(())
            }
        }

        struct RuntimeEffectFixture {
            app: WorkflowRuntimeDependencies,
            store: Arc<LocalEventStore>,
            fault: Arc<FaultInjector>,
            host: Arc<crate::workflow_execution_progress_fixture::ProgressFixture>,
            control_plane: WorkflowControlPlaneUsecase,
            stop_calls: Arc<std::sync::Mutex<Vec<(String, String)>>>,
            execution_id: String,
            node_execution_id: String,
            _directory: tempfile::TempDir,
        }

        pub(crate) struct SequentialRuntimeEffectFixture {
            pub(crate) _app: WorkflowRuntimeDependencies,
            pub(crate) store: Arc<LocalEventStore>,
            pub(crate) host: Arc<crate::workflow_execution_progress_fixture::ProgressFixture>,
            pub(crate) control_plane: WorkflowControlPlaneUsecase,
            calls: Arc<std::sync::Mutex<Vec<RuntimeEffectCall>>>,
            pub(crate) execution_id: String,
            pub(crate) first_node_execution_id: String,
            pub(crate) first_agent_session_id: String,
            _directory: tempfile::TempDir,
        }

        async fn runtime_effect_fixture(
            completion: bool,
            stop_fails: bool,
        ) -> RuntimeEffectFixture {
            let stop_calls = Arc::new(std::sync::Mutex::new(Vec::new()));
            let sessions = recording_agent_sessions(
                stop_calls.clone(),
                Arc::new(std::sync::Mutex::new(Vec::new())),
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
                if stop_fails {
                    EFFECT_AGENT_SESSION_ID.to_string()
                } else {
                    String::new()
                },
            );
            runtime_effect_fixture_with_sessions(completion, sessions, stop_calls).await
        }

        async fn runtime_effect_fixture_with_sessions(
            completion: bool,
            sessions: Arc<dyn NodeSessionService>,
            stop_calls: Arc<std::sync::Mutex<Vec<(String, String)>>>,
        ) -> RuntimeEffectFixture {
            let directory = tempfile::tempdir().unwrap();
            let fault = Arc::new(FaultInjector::new());
            let mut config = LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            );
            config.fault = fault.clone();
            let store = LocalEventStore::open(config).unwrap();
            let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
                store.clone(),
            ));
            let host = Arc::new(crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(), app.clone(), sessions, Arc::new(
                    crate::usecase_workflow_execution_progress_test_helpers::TestWorktrees::default(
                    ),
                ), Arc::new(AcceptingWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(directory.path().into(), None)),
            ));
            let nodes = vec![NodeDefinition {
                name: EFFECT_NODE_NAME.to_string(),
                kind: NodeKind::Session {
                    spec: SessionSpec {
                        provider: ProviderKind::Codex,
                        model: None,
                        permission: None,
                        prompts: SessionPrompts {
                            user: vec!["prompts/instructions/policy-confirmation.md".to_string()],
                            ..SessionPrompts::default()
                        },
                    },
                    artifact: None,
                },
                input: Vec::new(),
            }];
            use releashd::test_support::integration::workflow as wf;
            let mut nodes = nodes;
            if completion {
                nodes.push(NodeDefinition {
                    name: "main".into(),
                    kind: NodeKind::Sequence(wf::SequenceSpec {
                        children: vec![wf::SequenceChild {
                            name: EFFECT_NODE_NAME.into(),
                            approval: true,
                            isolated: false,
                            lifetime: None,
                            inputs: vec![],
                            loop_guard: None,
                            next: wf::Next::To(wf::Target::Exit),
                        }],
                    }),
                    ..Default::default()
                });
            }
            let workflow = WorkflowDefinitionContent {
                name: "runtime-effect-test".to_string(),
                description: String::new(),
                schemas: Default::default(),
                nodes,
                entry: if completion { "main" } else { EFFECT_NODE_NAME }.into(),
            };
            let execution_id = host
                .start(workflow, EFFECT_WORKTREE_PATH, None)
                .await
                .unwrap();
            let snapshot = host
                .progress
                .test_load_execution(&execution_id)
                .await
                .unwrap();
            let node_execution_id = snapshot
                .node_executions
                .iter()
                .find(|node| node.node_name == EFFECT_NODE_NAME)
                .unwrap()
                .id
                .clone();
            let node = snapshot
                .node_executions
                .iter()
                .find(|node| node.id == node_execution_id)
                .unwrap();
            assert_eq!(
                node.status,
                NodeExecutionStatus::Running,
                "unexpected activation state"
            );
            assert_eq!(
                snapshot.connected_session(&node.id),
                Some(EFFECT_AGENT_SESSION_ID)
            );
            let control_plane = host.control_plane.clone();
            RuntimeEffectFixture {
                app,
                store,
                fault,
                host,
                control_plane,
                stop_calls,
                execution_id,
                node_execution_id: node_execution_id.to_string(),
                _directory: directory,
            }
        }

        pub(crate) async fn sequential_runtime_effect_fixture() -> SequentialRuntimeEffectFixture {
            let directory = tempfile::tempdir().unwrap();
            let store = LocalEventStore::open(LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ))
            .unwrap();
            let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
                store.clone(),
            ));
            let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
            let host = Arc::new(crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(), app.clone(), Arc::new(OrderedWorkflowAgentSessions {
                    calls: calls.clone(),
                }), Arc::new(
                    crate::usecase_workflow_execution_progress_test_helpers::TestWorktrees::default(
                    ),
                ), Arc::new(AcceptingWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(directory.path().into(), None)),
            ));
            let session_node = |name: &str| NodeDefinition {
                name: name.to_string(),
                kind: NodeKind::Session {
                    spec: SessionSpec {
                        provider: ProviderKind::Codex,
                        model: None,
                        permission: None,
                        prompts: SessionPrompts {
                            user: vec!["prompts/instructions/policy-confirmation.md".to_string()],
                            ..SessionPrompts::default()
                        },
                    },
                    artifact: None,
                },
                input: Vec::new(),
            };
            let workflow =
                WorkflowDefinitionContent {
                    name: "runtime-effect-order-test".to_string(),
                    description: String::new(),
                    schemas: Default::default(),
                    nodes: vec![
                        NodeDefinition {
                            name: "main".to_string(),
                            kind: NodeKind::Sequence(SequenceSpec {
                                children: vec![
                                releashd::test_support::integration::workflow::SequenceChild {
                                    approval:false, isolated:false,
                                    name: "agent-one".into(),
                                    inputs: vec![],
                                    lifetime: None,
                                    loop_guard: None,
                                    next: releashd::test_support::integration::workflow::Next::To(
                                        releashd::test_support::integration::workflow::Target::Node(
                                            "agent-two".into(),
                                        ),
                                    ),
                                },
                                releashd::test_support::integration::workflow::SequenceChild {
                                    approval:false, isolated:false,
                                    name: "agent-two".into(),
                                    inputs: vec![],
                                    lifetime: None,
                                    loop_guard: None,
                                    next: releashd::test_support::integration::workflow::Next::To(
                                        releashd::test_support::integration::workflow::Target::Exit,
                                    ),
                                },
                            ],
                            }),
                            input: Vec::new(),
                        },
                        session_node("agent-one"),
                        session_node("agent-two"),
                    ],
                    entry: "main".to_string(),
                };
            let execution_id = host
                .start(workflow, EFFECT_WORKTREE_PATH, None)
                .await
                .unwrap();
            let snapshot = host
                .progress
                .test_load_execution(&execution_id)
                .await
                .unwrap();
            let first = snapshot
                .node_executions
                .iter()
                .find(|node| node.node_name == "agent-one")
                .unwrap();
            assert_eq!(first.status, NodeExecutionStatus::Running);
            let first_node_execution_id = first.id.clone();
            let first_agent_session_id = snapshot.connected_session(&first.id).unwrap().to_owned();
            let control_plane = host.control_plane.clone();
            SequentialRuntimeEffectFixture {
                _app: app,
                store,
                host,
                control_plane,
                calls,
                execution_id,
                first_node_execution_id: first_node_execution_id.to_string(),
                first_agent_session_id,
                _directory: directory,
            }
        }

        fn provider_stop_command(
            fixture: &RuntimeEffectFixture,
        ) -> ProviderExecutionTreeStopCommand {
            ProviderExecutionTreeStopCommand {
                conversation_after_stop:
                    releashd::test_support::integration::sessions::conversation_after_stop(
                        EFFECT_AGENT_SESSION_ID,
                    ),
                tree_id: fixture.execution_id.clone(),
                node_execution_id: fixture.node_execution_id.clone(),
                binding_id: "binding-effect-test".to_string(),
            }
        }

        async fn persisted_node_status(fixture: &RuntimeEffectFixture) -> NodeExecutionStatus {
            persisted_node(fixture).await.status
        }

        async fn persisted_node(
            fixture: &RuntimeEffectFixture,
        ) -> releashd::test_support::integration::workflow::RuntimeNodeExecution {
            persisted_node_for(
                &fixture.store,
                &fixture.execution_id,
                &fixture.node_execution_id,
            )
            .await
        }

        async fn persisted_node_for(
            store: &Arc<LocalEventStore>,
            execution_id: &str,
            node_execution_id: &str,
        ) -> releashd::test_support::integration::workflow::RuntimeNodeExecution {
            let backend = releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                store.clone(),
            );
            releashd::test_support::integration::workflow::fold_tree_from(&backend, execution_id)
                .await
                .unwrap()
                .unwrap()
                .aggregate
                .node_executions
                .iter()
                .find(|node| node.id == node_execution_id)
                .unwrap()
                .clone()
        }

        #[tokio::test]
        pub async fn test_started実行木登録_store未管理ならsession_storeを返す() {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            let unmanaged = fixture.host.progress.test_with_trees(Arc::new(
                releashd::test_support::integration::workflow::ExecutionTreeFactRepository::new(
                    None,
                ),
            ));

            // When
            let error = unmanaged
                .test_register_started_execution_tree(&fixture.execution_id)
                .await
                .unwrap_err();

            // Then
            assert!(matches!(error, WorkflowError::Technical(_)));
        }

        #[tokio::test]
        pub async fn test_started実行木登録_tree不在ならexecution_not_foundを返す() {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            let missing_tree_id = "00000000-0000-4000-8000-000000000099";

            // When
            let error = fixture
                .host
                .progress
                .test_register_started_execution_tree(missing_tree_id)
                .await
                .unwrap_err();

            // Then
            assert!(matches!(
                error,
                WorkflowError::NotFound(message) if message == format!("No workflow execution found for session '{missing_tree_id}'")
            ));
        }

        #[tokio::test]
        pub async fn test_started実行木登録_inactive_treeならinvalid_stateを返す() {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            let session_id = "agent-session-00000000000000000000000000000003";
            LocalAgentSessionRepository::new(fixture.store.clone())
                .create(
                    AgentSession::create(
                        session_id,
                        WorkspaceIdentity::new(EFFECT_WORKTREE_PATH),
                        EFFECT_WORKTREE_PATH,
                        ProviderKind::Codex,
                        Default::default(),
                        AgentSessionTreeLocation::session_tree_root(session_id).unwrap(),
                    )
                    .unwrap(),
                    "create-inactive-started-tree",
                )
                .await
                .unwrap();
            let meta = crate::usecase_workflow_execution_progress::stored_meta(
                &fixture.store,
                session_id,
                session_id,
            )
            .await;
            releashd::test_support::integration::workflow::append_single_fact(
                &fixture.store,
                &meta,
                &NodeFact::ExecutionCompleted,
                2000,
            )
            .await
            .unwrap();

            let error = fixture
                .host
                .progress
                .test_register_started_execution_tree(session_id)
                .await
                .unwrap_err();

            // When / Then
            assert!(matches!(error, WorkflowError::InvalidState(_)));
        }

        #[tokio::test]
        pub async fn test_session実行木のreconciliationは完了済みnodeに喪失を記録せずstopを記録する(
        ) {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            let session_id = "agent-session-00000000000000000000000000000004";
            LocalAgentSessionRepository::new(fixture.store.clone())
                .create(
                    AgentSession::create(
                        session_id,
                        WorkspaceIdentity::new(EFFECT_WORKTREE_PATH),
                        EFFECT_WORKTREE_PATH,
                        ProviderKind::Codex,
                        Default::default(),
                        AgentSessionTreeLocation::session_tree_root(session_id).unwrap(),
                    )
                    .unwrap(),
                    "create-reserved-before-commit",
                )
                .await
                .unwrap();

            crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(
                &fixture.host,
                &fixture.app,
            )
            .await
            .unwrap();

            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                session_id,
            )
            .await
            .unwrap();
            assert!(!records
                .iter()
                .any(|record| matches!(record.fact, NodeFact::ProcessExited(_))));
            fixture
                .host
                .progress
                .test_register_started_execution_tree(session_id)
                .await
                .unwrap();

            // When
            let recorded = fixture
                .control_plane
                .record_provider_stop(
                    ProviderExecutionTreeStopCommand {
                        conversation_after_stop:
                            releashd::test_support::integration::sessions::conversation_after_stop(
                                session_id,
                            ),
                        tree_id: session_id.to_string(),
                        node_execution_id: session_id.to_string(),
                        binding_id: "binding-reserved-before-commit".to_string(),
                    },
                    &[],
                )
                .await
                .unwrap();
            fixture
                .control_plane
                .advance_after_provider_stop(recorded)
                .await
                .unwrap();

            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                session_id,
            )
            .await
            .unwrap();
            // Then
            assert!(records
                .iter()
                .any(|record| matches!(record.fact, NodeFact::StopReceived(_))));
            let backend = releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                fixture.store.clone(),
            );
            let folded = releashd::test_support::integration::workflow::folded_session_tree(
                &backend, session_id,
            )
            .await;
            let node = folded
                .tree()
                .aggregate
                .node_executions
                .iter()
                .find(|node| node.id == session_id)
                .unwrap();
            assert_eq!(
                node.completion_signals,
                releashd::test_support::integration::workflow::NodeCompletionSignalState::Pending
            );
            assert_eq!(node.status, NodeExecutionStatus::Completed);
            assert_eq!(
                folded.sessions()[session_id].activity().current(),
                releashd::test_support::integration::workflow::AgentSessionActivity::AwaitingInstruction
            );
            let workspace_node =
                releashd::test_support::integration::workspace::node_for_execution(
                    &*SqliteWorkspaceTreeRepository::new(
                        fixture.store.clone(),
                        std::sync::Arc::new(FailureRecordStore::default()),
                    ),
                    &releashd::test_support::integration::workspace::WorkspaceIdentity::new(
                        EFFECT_WORKTREE_PATH,
                    ),
                    session_id,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                workspace_node.status_classification,
                WorkspaceNodeStatusClassification::Idle
            );

            let restarted = crate::workflow_execution_progress_fixture::ProgressFixture::new(
                fixture._directory.path(), fixture.app.clone(), Arc::new(FailingWorkflowAgentSessions), Arc::new(releashd::test_support::integration::workflow::RepositoryIsolatedWorktreeGateway), Arc::new(UnusedWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(fixture._directory.path().into(), None)),
            );
            crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(
                &restarted,
                &fixture.app,
            )
            .await
            .unwrap();

            let restarted_fold =
                releashd::test_support::integration::workflow::folded_session_tree(
                    &backend, session_id,
                )
                .await;
            let restarted_node = restarted_fold
                .tree()
                .aggregate
                .node_executions
                .iter()
                .find(|node| node.id == session_id)
                .unwrap();
            assert_eq!(
                restarted_node.completion_signals,
                releashd::test_support::integration::workflow::NodeCompletionSignalState::Pending
            );
            assert_eq!(
                restarted_fold.sessions()[session_id].activity().current(),
                releashd::test_support::integration::workflow::AgentSessionActivity::AwaitingInstruction
            );
            assert_eq!(
                releashd::test_support::integration::workspace::node_for_execution(
                    &*SqliteWorkspaceTreeRepository::new(
                        fixture.store.clone(),
                        std::sync::Arc::new(FailureRecordStore::default())
                    ),
                    &releashd::test_support::integration::workspace::WorkspaceIdentity::new(
                        EFFECT_WORKTREE_PATH
                    ),
                    session_id
                )
                .await
                .unwrap()
                .unwrap()
                .status_classification,
                WorkspaceNodeStatusClassification::Idle
            );
            assert!(
                !releashd::test_support::integration::workflow::read_tree_records(
                    &fixture.store,
                    session_id
                )
                .await
                .unwrap()
                .iter()
                .any(|record| matches!(record.fact, NodeFact::ProcessExited(_)))
            );
        }

        #[tokio::test]
        pub async fn test_session実行木登録失敗後もreconciliationはプロセス喪失を記録しない() {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            let session_id = "agent-session-registration-failed";
            LocalAgentSessionRepository::new(fixture.store.clone())
                .create(
                    AgentSession::create(
                        session_id,
                        WorkspaceIdentity::new(EFFECT_WORKTREE_PATH),
                        EFFECT_WORKTREE_PATH,
                        ProviderKind::Codex,
                        Default::default(),
                        AgentSessionTreeLocation::session_tree_root(session_id).unwrap(),
                    )
                    .unwrap(),
                    "create-registration-failed",
                )
                .await
                .unwrap();
            let unmanaged = fixture.host.progress.test_with_trees(Arc::new(
                releashd::test_support::integration::workflow::ExecutionTreeFactRepository::new(
                    None,
                ),
            ));
            // When
            assert!(unmanaged
                .test_register_started_execution_tree(session_id)
                .await
                .is_err());

            crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(
                &fixture.host,
                &fixture.app,
            )
            .await
            .unwrap();

            // Then
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                session_id,
            )
            .await
            .unwrap();
            assert!(!records
                .iter()
                .any(|record| matches!(record.fact, NodeFact::ProcessExited(_))));
        }

        #[tokio::test]
        pub async fn test_session起動_provider起動時にはattach済みでstop_receivedになる() {
            // Given
            let directory = tempfile::tempdir().unwrap();
            let store = LocalEventStore::open(LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ))
            .unwrap();
            let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
                store.clone(),
            ));
            let sessions = Arc::new(StopDuringActivationWorkflowAgentSessions {
                control_plane: tokio::sync::Mutex::new(None),
                execution_id: std::sync::Mutex::new(None),
                activation_count: std::sync::atomic::AtomicUsize::new(0),
                confirmation_count: std::sync::atomic::AtomicUsize::new(0),
            });
            let host = Arc::new(crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(), app.clone(), sessions.clone(), Arc::new(
                    crate::usecase_workflow_execution_progress_test_helpers::TestWorktrees::default(
                    ),
                ), Arc::new(AcceptingWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(directory.path().into(), None)),
            ));
            *sessions.control_plane.lock().await = Some(Arc::new(host.control_plane.clone()));
            let workflow = WorkflowDefinitionContent {
                name: "stop-during-activation".to_string(),
                description: String::new(),
                schemas: Default::default(),
                nodes: vec![NodeDefinition {
                    name: "main".to_string(),
                    kind: NodeKind::Session {
                        spec: SessionSpec {
                            provider: ProviderKind::Codex,
                            model: None,
                            permission: None,
                            prompts: SessionPrompts {
                                user: vec![
                                    "prompts/instructions/policy-confirmation.md".to_string()
                                ],
                                ..SessionPrompts::default()
                            },
                        },
                        artifact: None,
                    },
                    input: Vec::new(),
                }],
                entry: "main".to_string(),
            };

            // When
            let execution_id = host
                .start(workflow, EFFECT_WORKTREE_PATH, None)
                .await
                .unwrap();

            // Then
            let snapshot = host
                .progress
                .test_load_execution(&execution_id)
                .await
                .unwrap();
            let node = snapshot
                .node_executions
                .iter()
                .find(|node| node.node_name == "main")
                .unwrap();
            assert_eq!(
                node.status,
                NodeExecutionStatus::Running,
                "unexpected activation state"
            );
            assert_eq!(
                node.completion_signals,
                releashd::test_support::integration::workflow::NodeCompletionSignalState::StopReceived
            );
            assert_eq!(
                snapshot.connected_session(&node.id),
                Some(EFFECT_AGENT_SESSION_ID)
            );
            assert_eq!(
                sessions
                    .confirmation_count
                    .load(std::sync::atomic::Ordering::SeqCst),
                1
            );
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &store,
                &execution_id,
            )
            .await
            .unwrap();
            let attached_seq = records
                .iter()
                .find_map(|record| match &record.fact {
                    NodeFact::SessionAttached(attached)
                        if attached.session_id == EFFECT_AGENT_SESSION_ID =>
                    {
                        Some(record.seq)
                    }
                    _ => None,
                })
                .unwrap();
            let stop_seq = records
                .iter()
                .find_map(|record| {
                    matches!(record.fact, NodeFact::StopReceived(_)).then_some(record.seq)
                })
                .unwrap();
            assert!(attached_seq < stop_seq);
        }

        #[tokio::test]
        pub async fn test_provider_stop_完了済み単独sessionと実行中workflowでnode完了信号を区別する(
        ) {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            let standalone_id = "agent-session-00000000000000000000000000000005";
            LocalAgentSessionRepository::new(fixture.store.clone())
                .create(
                    AgentSession::create(
                        standalone_id,
                        WorkspaceIdentity::new(EFFECT_WORKTREE_PATH),
                        EFFECT_WORKTREE_PATH,
                        ProviderKind::Codex,
                        Default::default(),
                        AgentSessionTreeLocation::session_tree_root(standalone_id).unwrap(),
                    )
                    .unwrap(),
                    "create-standalone-stop",
                )
                .await
                .unwrap();
            fixture
                .host
                .progress
                .test_register_started_execution_tree(standalone_id)
                .await
                .unwrap();

            // When
            let recorded = fixture
                .control_plane
                .record_provider_stop(
                    ProviderExecutionTreeStopCommand {
                        conversation_after_stop:
                            releashd::test_support::integration::sessions::conversation_after_stop(
                                standalone_id,
                            ),
                        tree_id: standalone_id.to_string(),
                        node_execution_id: standalone_id.to_string(),
                        binding_id: "binding-standalone-stop".to_string(),
                    },
                    &[],
                )
                .await
                .unwrap();
            fixture
                .control_plane
                .advance_after_provider_stop(recorded)
                .await
                .unwrap();
            let recorded = fixture
                .control_plane
                .record_provider_stop(provider_stop_command(&fixture), &[])
                .await
                .unwrap();
            fixture
                .control_plane
                .advance_after_provider_stop(recorded)
                .await
                .unwrap();

            // Then
            let backend = releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                fixture.store.clone(),
            );
            for (tree_id, node_execution_id) in [
                (standalone_id, standalone_id),
                (
                    fixture.execution_id.as_str(),
                    fixture.node_execution_id.as_str(),
                ),
            ] {
                let folded = releashd::test_support::integration::workflow::fold_tree_from(
                    &backend, tree_id,
                )
                .await
                .unwrap()
                .unwrap();
                let node = folded
                    .aggregate
                    .node_executions
                    .iter()
                    .find(|node| node.id == node_execution_id)
                    .unwrap();
                assert_eq!(
                    node.completion_signals,
                    if tree_id == standalone_id {
                        releashd::test_support::integration::workflow::NodeCompletionSignalState::Pending
                    } else {
                        releashd::test_support::integration::workflow::NodeCompletionSignalState::StopReceived
                    }
                );
                assert_eq!(
                    node.status,
                    if tree_id == standalone_id {
                        NodeExecutionStatus::Completed
                    } else {
                        NodeExecutionStatus::Running
                    }
                );
            }
        }

        #[tokio::test]
        pub async fn test_session起動由来のactive木と同一worktreeでworkflowを起動できる() {
            // Given: 同じ worktree に active な Session 起動由来の木が登録されている
            let directory = tempfile::tempdir().unwrap();
            let store = LocalEventStore::open(LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ))
            .unwrap();
            let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
                store.clone(),
            ));
            let session_id = "agent-session-00000000000000000000000000000006";
            LocalAgentSessionRepository::new(store.clone())
                .create(
                    AgentSession::create(
                        session_id,
                        WorkspaceIdentity::new(EFFECT_WORKTREE_PATH),
                        EFFECT_WORKTREE_PATH,
                        ProviderKind::Codex,
                        Default::default(),
                        AgentSessionTreeLocation::session_tree_root(session_id).unwrap(),
                    )
                    .unwrap(),
                    "create-session-workflow-coexistence",
                )
                .await
                .unwrap();
            let host = Arc::new(crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(), app.clone(), Arc::new(RecordingWorkflowAgentSessions {
                    stop_calls: Arc::new(std::sync::Mutex::new(Vec::new())),
                    prepare_calls: Arc::new(std::sync::Mutex::new(Vec::new())),
                    provider_running_checks: Arc::new(std::sync::Mutex::new(Vec::new())),
                    recovery_fails: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                    failing_agent_session_id: String::new(),
                }), Arc::new(
                    crate::usecase_workflow_execution_progress_test_helpers::TestWorktrees::default(
                    ),
                ), Arc::new(AcceptingWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(directory.path().into(), None)),
            ));
            host.progress
                .test_register_started_execution_tree(session_id)
                .await
                .unwrap();
            let workflow = WorkflowDefinitionContent {
                name: "coexisting-workflow".to_string(),
                description: String::new(),
                schemas: Default::default(),
                nodes: vec![NodeDefinition {
                    name: "main".to_string(),
                    kind: NodeKind::Session {
                        spec: SessionSpec {
                            provider: ProviderKind::Codex,
                            model: None,
                            permission: None,
                            prompts: SessionPrompts {
                                user: vec![
                                    "prompts/instructions/policy-confirmation.md".to_string()
                                ],
                                ..SessionPrompts::default()
                            },
                        },
                        artifact: None,
                    },
                    input: Vec::new(),
                }],
                entry: "main".to_string(),
            };

            // When: workflow の実行として同じ worktree に木を起こす
            let workflow_id = host
                .start(workflow.clone(), EFFECT_WORKTREE_PATH, None)
                .await
                .unwrap();

            // Then
            assert!(host.progress.test_load_execution(session_id).await.is_ok());
            assert!(host
                .progress
                .test_load_execution(&workflow_id)
                .await
                .is_ok());
            let second = host.start(workflow, EFFECT_WORKTREE_PATH, None).await;
            assert_ne!(second.unwrap(), workflow_id);
        }

        async fn wait_for_single_terminal_stop(fixture: &RuntimeEffectFixture) {
            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                fixture
                    .control_plane
                    .wait_session_stop(EFFECT_AGENT_SESSION_ID),
            )
            .await
            .expect("waiting for terminal stop task to finish, still pending");
            let observed = releashd::test_support::wait_until(
                std::time::Duration::from_secs(5),
                "terminal stop effect after durable commit",
                async || fixture.stop_calls.lock().unwrap().clone(),
                |calls| !calls.is_empty(),
            )
            .await;
            assert_eq!(
                observed.as_slice(),
                &[(
                    fixture.node_execution_id.clone(),
                    EFFECT_AGENT_SESSION_ID.to_string(),
                )]
            );
        }

        #[tokio::test]
        pub async fn test_provider_stop_provider_lifecycle_commit失敗後も停止effectを実行する() {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            fixture
                .host
                .runtime
                .submit_output(SubmitOutputCommand {
                    node_execution_id: fixture.node_execution_id.clone(),
                    artifact: None,
                })
                .await
                .unwrap();
            fixture.fault.arm_fail_before_commit();
            let scope = ProviderLifecycleScope::new(EFFECT_AGENT_SESSION_ID).unwrap();
            let lifecycle_events = vec![ScopedProviderLifecycleEvent::new(
                scope,
                ProviderLifecycleEvent::stop_observed("binding-effect-test").unwrap(),
            )];

            // When
            let result = async {
                let recorded = fixture
                    .control_plane
                    .record_provider_stop(provider_stop_command(&fixture), &lifecycle_events)
                    .await?;
                fixture
                    .control_plane
                    .advance_after_provider_stop(recorded)
                    .await
            }
            .await;

            // Then
            assert!(result.is_ok(), "unexpected provider Stop error: {result:?}");
            assert_eq!(
                persisted_node_status(&fixture).await,
                NodeExecutionStatus::Completed
            );
            wait_for_single_terminal_stop(&fixture).await;
            let page = fixture
                .store
                .load_stream(LoadStreamRequest {
                    stream_id: StreamId::provider_lifecycle(EFFECT_AGENT_SESSION_ID).unwrap(),
                    after: None,
                    limit: 10,
                })
                .await
                .unwrap();
            assert!(page.events.is_empty());
        }

        #[tokio::test]
        pub async fn test_submit_agent_session停止失敗でも成功とsucceededを維持する() {
            // Given
            let fixture = runtime_effect_fixture(false, true).await;
            let recorded = fixture
                .control_plane
                .record_provider_stop(provider_stop_command(&fixture), &[])
                .await
                .unwrap();
            fixture
                .control_plane
                .advance_after_provider_stop(recorded)
                .await
                .unwrap();

            // When
            let result = fixture
                .host
                .runtime
                .submit_output(SubmitOutputCommand {
                    node_execution_id: fixture.node_execution_id.clone(),
                    artifact: None,
                })
                .await;

            // Then
            assert!(result.is_ok(), "unexpected Submit error: {result:?}");
            assert_eq!(
                persisted_node_status(&fixture).await,
                NodeExecutionStatus::Completed
            );
            wait_for_single_terminal_stop(&fixture).await;
        }

        #[tokio::test]
        pub async fn test_session終端_後続activateを停止完了に依存させず両方を実行する() {
            // Given
            let fixture = sequential_runtime_effect_fixture().await;
            fixture.calls.lock().unwrap().clear();
            let recorded = fixture
                .control_plane
                .record_provider_stop(
                    ProviderExecutionTreeStopCommand {
                        conversation_after_stop:
                            releashd::test_support::integration::sessions::conversation_after_stop(
                                &fixture.first_agent_session_id,
                            ),
                        tree_id: fixture.execution_id.clone(),
                        node_execution_id: fixture.first_node_execution_id.clone(),
                        binding_id: "binding-order-test".to_string(),
                    },
                    &[],
                )
                .await
                .unwrap();
            fixture
                .control_plane
                .advance_after_provider_stop(recorded)
                .await
                .unwrap();
            assert!(fixture.calls.lock().unwrap().is_empty());

            // When
            fixture
                .host
                .runtime
                .submit_output(SubmitOutputCommand {
                    node_execution_id: fixture.first_node_execution_id.clone(),
                    artifact: None,
                })
                .await
                .unwrap();

            // Then
            let snapshot = fixture
                .host
                .progress
                .test_load_execution(&fixture.execution_id)
                .await
                .unwrap();
            let second = snapshot
                .node_executions
                .iter()
                .find(|node| node.node_name == "agent-two")
                .unwrap();
            assert_eq!(second.status, NodeExecutionStatus::Running);
            let activate = RuntimeEffectCall::Activate {
                node_execution_id: second.id.to_string(),
                agent_session_id: snapshot.connected_session(&second.id).unwrap().to_owned(),
            };
            assert!(
                fixture.calls.lock().unwrap().contains(&activate),
                "Submit acceptance must activate the next Session without waiting for the stop effect"
            );
            let expected_stop = RuntimeEffectCall::Stop {
                node_execution_id: fixture.first_node_execution_id.clone(),
                agent_session_id: fixture.first_agent_session_id.clone(),
            };
            releashd::test_support::wait_until(
                std::time::Duration::from_secs(5),
                "terminal stop effect after durable commit",
                async || fixture.calls.lock().unwrap().clone(),
                |calls| calls.contains(&expected_stop),
            )
            .await;
        }

        #[tokio::test]
        pub async fn test_provider_stop受理_停止effect未完了でもcommitと後続処理が完了する() {
            // Given
            let fixture = runtime_effect_fixture_with_sessions(
                false,
                Arc::new(NeverResolvingStopWorkflowAgentSessions),
                Arc::new(std::sync::Mutex::new(Vec::new())),
            )
            .await;
            fixture
                .host
                .runtime
                .submit_output(SubmitOutputCommand {
                    node_execution_id: fixture.node_execution_id.clone(),
                    artifact: None,
                })
                .await
                .unwrap();

            // When
            let result = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                let recorded = fixture
                    .control_plane
                    .record_provider_stop(provider_stop_command(&fixture), &[])
                    .await?;
                fixture
                    .control_plane
                    .advance_after_provider_stop(recorded)
                    .await
            })
            .await;

            // Then
            let result = result.expect(
                "waiting for provider Stop acceptance, still pending with session stop blocked",
            );
            assert!(result.is_ok(), "unexpected provider Stop error: {result:?}");
            assert_eq!(
                persisted_node_status(&fixture).await,
                NodeExecutionStatus::Completed
            );
        }

        #[tokio::test]
        pub async fn test_終端済みsessionへの再stop_確定状態と停止回数を変えない() {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            let recorded = fixture
                .control_plane
                .record_provider_stop(provider_stop_command(&fixture), &[])
                .await
                .unwrap();
            fixture
                .control_plane
                .advance_after_provider_stop(recorded)
                .await
                .unwrap();
            fixture
                .host
                .runtime
                .submit_output(SubmitOutputCommand {
                    node_execution_id: fixture.node_execution_id.clone(),
                    artifact: None,
                })
                .await
                .unwrap();
            assert_eq!(
                persisted_node_status(&fixture).await,
                NodeExecutionStatus::Completed
            );
            wait_for_single_terminal_stop(&fixture).await;

            // When
            let result = async {
                let recorded = fixture
                    .control_plane
                    .record_provider_stop(provider_stop_command(&fixture), &[])
                    .await?;
                fixture
                    .control_plane
                    .advance_after_provider_stop(recorded)
                    .await
            }
            .await;

            // Then
            assert!(result.is_ok(), "unexpected repeated Stop error: {result:?}");
            assert_eq!(
                persisted_node_status(&fixture).await,
                NodeExecutionStatus::Completed
            );
            wait_for_single_terminal_stop(&fixture).await;
        }

        #[tokio::test]
        pub async fn test_承認_agent_session停止失敗でも成功とsucceededを維持する() {
            // Given
            let fixture = runtime_effect_fixture(true, true).await;
            fixture
                .host
                .runtime
                .submit_output(SubmitOutputCommand {
                    node_execution_id: fixture.node_execution_id.clone(),
                    artifact: None,
                })
                .await
                .unwrap();
            let recorded = fixture
                .control_plane
                .record_provider_stop(provider_stop_command(&fixture), &[])
                .await
                .unwrap();
            fixture
                .control_plane
                .advance_after_provider_stop(recorded)
                .await
                .unwrap();
            let waiting = fixture
                .host
                .progress
                .test_load_execution(&fixture.execution_id)
                .await
                .unwrap();
            assert_eq!(
                waiting
                    .node_executions
                    .iter()
                    .find(|node| node.id == fixture.node_execution_id.as_str())
                    .unwrap()
                    .status,
                NodeExecutionStatus::WaitingApproval
            );

            // When
            let result = fixture
                .control_plane
                .resolve_approval(ApprovalCommand {
                    execution_id: fixture.execution_id.clone(),
                    node_name: EFFECT_NODE_NAME.to_string(),
                    node_execution_id: Some(
                        releashd::test_support::integration::workflow::NodeExecutionId::new(
                            fixture.node_execution_id.clone(),
                        )
                        .unwrap(),
                    ),
                    comment: None,
                })
                .await;

            // Then
            assert!(result.is_ok(), "unexpected approval error: {result:?}");
            assert_eq!(
                persisted_node_status(&fixture).await,
                NodeExecutionStatus::Completed
            );
            wait_for_single_terminal_stop(&fixture).await;
        }

        #[tokio::test]
        pub async fn test_失敗確定_版の競合では事実とnodeの状態を変更しない() {
            // Given
            let fixture = runtime_effect_fixture(false, false).await;
            let before = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &fixture.execution_id,
            )
            .await
            .unwrap()
            .len();
            let runtime_error = WorkflowError::Conflict("version conflict".into());

            // When
            let result = fixture
                .host
                .progress
                .test_settle_runtime_failure_for_node(
                    &fixture.execution_id,
                    &releashd::test_support::integration::workflow::NodeExecutionId::new(
                        fixture.node_execution_id.clone(),
                    )
                    .unwrap(),
                    &runtime_error,
                )
                .await;

            // Then
            assert!(matches!(
                result,
                Err(WorkflowError::Conflict(reason)) if reason == "version conflict"
            ));
            assert_eq!(
                releashd::test_support::integration::workflow::read_tree_records(
                    &fixture.store,
                    &fixture.execution_id
                )
                .await
                .unwrap()
                .len(),
                before
            );
            assert_eq!(
                persisted_node_status(&fixture).await,
                NodeExecutionStatus::Running
            );
            assert!(fixture.stop_calls.lock().unwrap().is_empty());
        }

        #[tokio::test]
        pub async fn test_failure_settlement_異常の記録はsessionをrunningのまま維持する() {
            // Given
            let fixture = runtime_effect_fixture(false, true).await;
            let runtime_error = WorkflowError::AgentSessionRejected("runtime failed".to_string());

            // When
            let result = fixture
                .host
                .progress
                .test_settle_runtime_failure_for_node(
                    &fixture.execution_id,
                    &releashd::test_support::integration::workflow::NodeExecutionId::new(
                        fixture.node_execution_id.clone(),
                    )
                    .unwrap(),
                    &runtime_error,
                )
                .await;

            // Then
            assert!(
                result.is_ok(),
                "unexpected failure settlement error: {result:?}"
            );
            let settled = fixture
                .host
                .progress
                .test_load_execution(&fixture.execution_id)
                .await
                .unwrap();
            assert_eq!(
                settled
                    .node_executions
                    .iter()
                    .find(|node| node.id == fixture.node_execution_id.as_str())
                    .unwrap()
                    .status,
                NodeExecutionStatus::Running
            );
            assert_eq!(fixture.stop_calls.lock().unwrap().len(), 0);
        }
    }

    pub(crate) mod startup_recovery_tests {
        use super::*;

        #[tokio::test]
        pub async fn test_startup_reconciliation_stop事実がある完了済みsession木でもleafを再起動しない(
        ) {
            // Given
            let directory = tempfile::tempdir().unwrap();
            let store = LocalEventStore::open(LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ))
            .unwrap();
            let session_id = "agent-session-00000000000000000000000000000007";
            LocalAgentSessionRepository::new(store.clone())
                .create(
                    AgentSession::create(
                        session_id,
                        WorkspaceIdentity::new("/repo/session-startup"),
                        "/repo/session-startup",
                        ProviderKind::Codex,
                        Default::default(),
                        AgentSessionTreeLocation::session_tree_root(session_id).unwrap(),
                    )
                    .unwrap(),
                    "create-startup-session",
                )
                .await
                .unwrap();
            let meta = crate::usecase_workflow_execution_progress::stored_meta(
                &store, session_id, session_id,
            )
            .await;
            releashd::test_support::integration::workflow::append_single_fact(
                &store,
                &meta,
                &crate::usecase_workflow_execution_progress::stopped(),
                2000,
            )
            .await
            .unwrap();
            let before = releashd::test_support::integration::workflow::read_tree_records(
                &store, session_id,
            )
            .await
            .unwrap()
            .len();
            let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
                store.clone(),
            ));
            let host = crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(), app.clone(), Arc::new(FailingWorkflowAgentSessions), Arc::new(releashd::test_support::integration::workflow::RepositoryIsolatedWorktreeGateway), Arc::new(UnusedWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(directory.path().into(), None)),
            );

            // When
            crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(&host, &app)
                .await
                .unwrap();

            let snapshot = host.progress.test_load_execution(session_id).await.unwrap();
            let node = snapshot
                .node_executions
                .iter()
                .find(|node| node.id == session_id)
                .unwrap();
            // Then
            assert_eq!(
                node.completion_signals,
                releashd::test_support::integration::workflow::NodeCompletionSignalState::Pending
            );
            assert_eq!(
                releashd::test_support::integration::workflow::read_tree_records(
                    &store, session_id
                )
                .await
                .unwrap()
                .len(),
                before
            );
        }

        async fn append_started_session_tree(
            store: &Arc<LocalEventStore>,
            tree_id: &str,
            worktree_path: &str,
            timestamp_ms: i64,
        ) {
            let definition = WorkflowDefinitionContent {
                name: format!("workflow-{tree_id}"),
                description: String::new(),
                schemas: Default::default(),
                nodes: vec![
                    NodeDefinition {
                        name: "main".to_string(),
                        kind: NodeKind::Sequence(SequenceSpec {
                            children: vec![
                                releashd::test_support::integration::workflow::SequenceChild {
                                    approval: false,
                                    isolated: false,
                                    name: "impl".into(),
                                    inputs: vec![],
                                    lifetime: None,
                                    loop_guard: None,
                                    next: releashd::test_support::integration::workflow::Next::To(
                                        releashd::test_support::integration::workflow::Target::Exit,
                                    ),
                                },
                            ],
                        }),
                        input: Vec::new(),
                    },
                    NodeDefinition {
                        name: "impl".to_string(),
                        kind: NodeKind::Session {
                            spec: SessionSpec {
                                provider: ProviderKind::Codex,
                                model: None,
                                permission: None,
                                prompts: Default::default(),
                            },
                            artifact: None,
                        },
                        input: Vec::new(),
                    },
                ],
                entry: "main".to_string(),
            };
            let definition = definition
                .load(&mut releashd::test_support::integration::workflow::new_definition_id)
                .unwrap();
            let child_definition = definition.ids_by_display_name("impl").pop().unwrap();
            let root_meta = NodeFactMeta {
                tree_id: tree_id.to_string(),
                node_execution_id:
                    releashd::test_support::integration::workflow::NodeExecutionId::new(
                        tree_id.to_string(),
                    )
                    .unwrap(),
                parent_id: None,
                node_name: "main".to_string(),
                kind: NodeKindName::Sequence,
                attempt: 1,
            };
            releashd::test_support::integration::workflow::append_single_fact(
                store,
                &root_meta,
                &NodeFact::Started(StartedFact {
                    definition_id: definition.entry().clone(),
                    inheritance: Default::default(),
                    parent: None,
                    root: Some(Box::new(TreeRootFact {
                        repository_root: None,
                        workspace_identity: worktree_path.to_string(),
                        worktree_path: worktree_path.to_string(),
                        request: String::new(),
                        workflow_name: definition.name().to_owned(),
                        definition: Some(definition),
                        launched_as: ExecutionTreeLaunch::Workflow,
                    })),
                }),
                timestamp_ms,
            )
            .await
            .unwrap();
            let child_meta = NodeFactMeta {
                tree_id: tree_id.to_string(),
                node_execution_id:
                    releashd::test_support::integration::workflow::NodeExecutionId::new(format!(
                        "{tree_id}-session"
                    ))
                    .unwrap(),
                parent_id: Some(
                    releashd::test_support::integration::workflow::NodeExecutionId::new(
                        tree_id.to_string(),
                    )
                    .unwrap(),
                ),
                node_name: "impl".to_string(),
                kind: NodeKindName::Session,
                attempt: 1,
            };
            releashd::test_support::integration::workflow::append_single_fact(
                store,
                &child_meta,
                &NodeFact::Started(StartedFact {
                    definition_id: child_definition,
                    inheritance: Default::default(),
                    parent: Some(ExecutionParentRef::sequence_child(
                        releashd::test_support::integration::workflow::NodeExecutionId::new(
                            tree_id.into(),
                        )
                        .unwrap(),
                    )),
                    root: None,
                }),
                timestamp_ms + 1,
            )
            .await
            .unwrap();
        }

        #[tokio::test]
        pub async fn test_startup_reconciliation_壊れたtreeの後続treeも処理する() {
            const CORRUPT_TREE_ID: &str = "00000000-0000-4000-8000-000000000001";
            const VALID_TREE_ID: &str = "00000000-0000-4000-8000-000000000002";

            // Given
            let directory = tempfile::tempdir().unwrap();
            let store = LocalEventStore::open(LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ))
            .unwrap();
            append_started_session_tree(&store, CORRUPT_TREE_ID, "/repo/corrupt", 1).await;
            store
                .append_node_event(
                    NewNodeEventRow {
                        tree_id: CORRUPT_TREE_ID.to_string(),
                        node_execution_id: CORRUPT_TREE_ID.to_string(),
                        parent_id: None,
                        node_name: "main".to_string(),
                        kind: "session".to_string(),
                        attempt: 1,
                        event_type: "submit_received".to_string(),
                        session_id: None,
                        detail: "{".to_string(),
                    },
                    Some(4),
                )
                .await
                .unwrap();
            append_started_session_tree(&store, VALID_TREE_ID, "/repo/valid", 5).await;
            let valid_records = releashd::test_support::integration::workflow::read_tree_records(
                &store,
                VALID_TREE_ID,
            )
            .await
            .unwrap();
            releashd::test_support::integration::workflow::append_single_fact(
                &store,
                &valid_records[1].meta,
                &crate::usecase_workflow_execution_progress::attached("already-started"),
                6,
            )
            .await
            .unwrap();
            let corrupt_count = releashd::test_support::integration::workflow::read_tree_records(
                &store,
                CORRUPT_TREE_ID,
            )
            .await
            .unwrap_err();
            assert!(corrupt_count.to_string().contains("decode"));
            let valid_count = releashd::test_support::integration::workflow::read_tree_records(
                &store,
                VALID_TREE_ID,
            )
            .await
            .unwrap()
            .len();

            let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
                store.clone(),
            ));
            let host = crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(), app.clone(), Arc::new(FailingWorkflowAgentSessions), Arc::new(releashd::test_support::integration::workflow::RepositoryIsolatedWorktreeGateway), Arc::new(UnusedWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(directory.path().into(), None)),
            );

            // When
            crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(&host, &app)
                .await
                .unwrap();
            // Then
            let corrupt = releashd::test_support::integration::workflow::fold_tree_from(
                &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                    store.clone(),
                ),
                CORRUPT_TREE_ID,
            )
            .await
            .unwrap()
            .unwrap();
            assert!(corrupt.aggregate.unreadable_reason().is_some());
            assert!(corrupt.aggregate.archive_record().is_none());
            assert_eq!(
                releashd::test_support::integration::workflow::read_tree_records(
                    &store,
                    VALID_TREE_ID
                )
                .await
                .unwrap()
                .len(),
                valid_count
            );
        }

        #[tokio::test]
        pub async fn test_起動時復旧_未対応permissionはabortせず読み込めない実行として残す() {
            const TREE_ID: &str = "00000000-0000-4000-8000-000000000004";
            use releashd::test_support::integration::workflow::UnreadableReason;
            // Given
            let directory = tempfile::tempdir().unwrap();
            let store = LocalEventStore::open(LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ))
            .unwrap();
            let mut fact = SessionExecutionTreeRootFacts::new(
                TREE_ID,
                releashd::test_support::integration::workflow::new_definition_id(),
                "/repo",
                "/repo",
                ProviderKind::Claude,
                None,
            )
            .unwrap()
            .started;
            let NodeFact::Started(StartedFact {
                root: Some(root), ..
            }) = &mut fact
            else {
                unreachable!();
            };
            root.launched_as =
                releashd::test_support::integration::workflow::ExecutionTreeLaunch::Workflow;
            let definition_id = root.definition.as_ref().unwrap().entry().clone();
            root.definition = Some(releashd::test_support::integration::workflow::parse_workflow_yaml(
                "name: session\ndescription: test\nnodes:\n  main: {session: {provider: claude, permission: auto}}"
            ).unwrap().load(&mut || definition_id.clone()).unwrap());
            let legacy_detail = releashd::test_support::integration::workflow::encode_detail(&fact)
                .unwrap()
                .replace(
                    r#""permission":"auto""#,
                    r#""permission":"bypassPermissions""#,
                );
            store
                .append_node_event(
                    NewNodeEventRow {
                        tree_id: TREE_ID.to_string(),
                        node_execution_id: TREE_ID.to_string(),
                        parent_id: None,
                        node_name: "session".to_string(),
                        kind: "session".to_string(),
                        attempt: 1,
                        event_type: "started".to_string(),
                        session_id: None,
                        detail: legacy_detail,
                    },
                    Some(1),
                )
                .await
                .unwrap();

            assert!(
                releashd::test_support::integration::workflow::read_tree_records(&store, TREE_ID)
                    .await
                    .is_err()
            );

            let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
                store.clone(),
            ));
            let host = crate::workflow_execution_progress_fixture::ProgressFixture::new(
                directory.path(), app.clone(), Arc::new(FailingWorkflowAgentSessions), Arc::new(releashd::test_support::integration::workflow::RepositoryIsolatedWorktreeGateway), Arc::new(UnusedWorktreeResolver),
                Arc::new(releashd::test_support::integration::workflow::WorkflowNodeProcesses::new(directory.path().into(), None)),
            );

            use releashd::test_support::integration::workflow::StoredWorkflowStartupRepository;
            use releashd::test_support::integration::workflow::{
                fold_tree_from, FactLogReadBackend,
            };
            let repository = Arc::new(StoredWorkflowStartupRepository(store.clone()));
            let connection = rusqlite::Connection::open(
                releashd::test_support::integration::persistence::StoreLayout::new(
                    directory.path(),
                )
                .database_path(),
            )
            .unwrap();
            let (queue, failure_store) =
                releashd::test_support::integration::platform::test_retrying_with_store();
            let runtime = host.progress;
            for _ in 0..2 {
                let startup =
                    releashd::test_support::integration::workflow::WorkflowStartupUsecase::new(
                        repository.clone(),
                        runtime.clone(),
                    );
                // When
                releashd::test_support::integration::platform::recover(&queue, &startup)
                    .await
                    .unwrap();
                // Then
                let after = fold_tree_from(&FactLogReadBackend::Live(store.clone()), TREE_ID)
                    .await
                    .unwrap()
                    .unwrap();
                let count: i64 = connection
                    .query_row("SELECT COUNT(*) FROM node_events", [], |row| row.get(0))
                    .unwrap();
                assert_eq!(count, 1);
                assert_eq!(
                    after.aggregate.unreadable_reason(),
                    Some(&UnreadableReason::DefinitionUnreadable {
                        fact_type: "started".into()
                    })
                );
                assert!(failure_store.records(TREE_ID).is_empty());
            }
        }
    }
}

#[tokio::test]
async fn test_同じworktreeへの同時開始はそれぞれの開始事実を保存する() {
    // Given
    let fixture = archive_fixture();
    let first = archive_workflow(&fixture);
    let second = archive_workflow(&fixture);
    tokio::pin!(first, second);
    // When
    assert!(futures_util::poll!(&mut first).is_pending());
    assert!(futures_util::poll!(&mut second).is_pending());
    let (a, b) = tokio::join!(first, second);
    // Then
    assert_ne!(a, b);
    for id in [a, b] {
        let rows =
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
                .await
                .unwrap();
        assert!(rows
            .iter()
            .any(|row| row.meta.tree_id == id && matches!(row.fact, NodeFact::Started(_))));
    }
}

#[tokio::test]
async fn test_archiveは最初の停止が失敗しても次のsessionを止める() {
    use crate::usecase_workflow_execution_progress_test_helpers::Fixture;
    // Given
    let fixture = Fixture::new(0);
    let id = fixture.start("  main: {fanout: {children: [one, two]}}\n  one: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}\n  two: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}").await;
    assert_eq!(fixture.sessions.live_sessions.lock().unwrap().len(), 2);
    fixture
        .sessions
        .stop_fails
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // When
    let result = fixture.archive_tree(&id).await;
    // Then
    assert!(result.unwrap_err().to_string().contains("stop failed"));
    assert_eq!(fixture.sessions.live_sessions.lock().unwrap().len(), 1);
}
#[tokio::test]
async fn test_restoreが起動前のsessionを開始する() {
    use std::sync::atomic::Ordering;
    // Given
    let fixture = archive_fixture();
    fixture
        .sessions
        .preparation_conflicts
        .store(true, Ordering::SeqCst);
    let id = archive_workflow(&fixture).await;
    fixture.runtime.archive_execution_tree(&id).await.unwrap();
    assert!(fixture.sessions.activated.lock().unwrap().is_empty());
    fixture
        .sessions
        .preparation_conflicts
        .store(false, Ordering::SeqCst);
    // When
    fixture.runtime.restore_execution_tree(&id).await.unwrap();
    // Then
    assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn test_archive停止は実行木を読み込めなくても進行中の起動を取り消す() {
    use releashd::test_support::integration::workflow::ExecutionTreeId;
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    let session = fixture
        .sessions
        .live_sessions
        .lock()
        .unwrap()
        .drain()
        .next()
        .unwrap();
    let node = fixture.sessions.activated.lock().unwrap()[0].clone();
    let (started, entered) = tokio::sync::oneshot::channel();
    *fixture.sessions.recovery_started.lock().unwrap() = Some(started);
    let node = facts::NodeExecutionId::new(node).unwrap();
    let resume = fixture
        .host
        .progress
        .test_resume_session_process(&id, &node, &session);
    tokio::pin!(resume);
    tokio::select! {
        result = &mut resume => panic!("resume ended before activation: {result:?}"),
        result = entered => result.unwrap(),
    }
    fixture
        .repository
        .archive(&ExecutionTreeId::new(&id).unwrap(), 5.0)
        .await
        .unwrap();
    let empty = archive_fixture();
    let progress =
        fixture
            .host
            .progress
            .test_with_trees(Arc::new(facts::ExecutionTreeFactRepository::new(Some(
                empty.store.clone(),
            ))));
    // When
    let (stopped, resumed) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(progress.test_stop_tree(&id), resume)
    })
    .await
    .expect("timed out waiting for archive stop and resume cancellation, join pending");
    // Then
    assert!(stopped.is_err());
    assert!(resumed.unwrap_err().to_string().contains("cancelled"));
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn test_実行中のコマンド停止_runtimeから停止するとプロセスを取り消す() {
    // Given
    use facts::{CommandLaunch, CommandProcessService, ExecutionTreeId, NodeExecutionId};
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let worktree = tempfile::tempdir().unwrap();
    let _gate = command_gate(worktree.path());
    let id = NodeExecutionId::new("running-command".into()).unwrap();
    let tree = "00000000-0000-4000-8000-000000000001".to_owned();
    fixture
        .host
        .node_processes
        .start(&CommandLaunch {
            execution_tree_id: ExecutionTreeId::new(tree.clone()).unwrap(),
            node_execution_id: id.clone(),
            worktree_path: worktree.path().to_str().unwrap().into(),
            command: "read -r line < release".into(),
            definition_env: Default::default(),
        })
        .unwrap();
    fixture
        .host
        .progress
        .test_active_command_executions()
        .lock()
        .await
        .insert(id.clone(), tree);

    // When
    fixture.host.runtime.shutdown_active_commands().await;

    // Then
    assert!(matches!(
        fixture.host.node_processes.wait_exit(&id).await,
        CommandExit::Cancelled
    ));
}

#[tokio::test]
async fn test_サーバ停止_command同期中も停止を受理する() {
    // Given
    use releashd::test_support::integration::daemon;
    let fixture = crate::usecase_workflow_execution_progress_test_helpers::Fixture::new(0);
    let admission = fixture.host.progress.test_hold_command_admission().await;
    let daemon = daemon::DaemonUsecase::test_with_repository(fixture.host.daemon.clone());
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    // When
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        daemon::stop_daemon_shared(&daemon, &sender),
    )
    .await
    .expect("timed out waiting for daemon stop acceptance, pending with command admission held")
    .unwrap();
    // Then
    drop(admission);
    assert_eq!(receiver.try_recv().unwrap(), 0);
    assert!(!daemon.admits(daemon::DaemonRequest::Operation).await);
}
