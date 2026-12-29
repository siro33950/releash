use releashd::test_support::integration::platform::install_capturing_logger;
use releashd::test_support::integration::platform::FailureRecordStore;
use releashd::test_support::integration::sessions::test_sessions;
use releashd::test_support::integration::sessions::AgentSessionLifecycleUsecase;
use releashd::test_support::integration::workflow::RepositoryIsolatedWorktreeGateway;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::providers::ProviderLifecycleUsecase;

use releashd::test_support::integration::sessions::AgentSessionHistoryMetadata;
use releashd::test_support::integration::sessions::AgentSessionHistoryResumeOutcome;
use releashd::test_support::integration::sessions::AgentSessionHistoryResumeRequest;
use releashd::test_support::integration::sessions::AgentSessionLaunchRequest;
use releashd::test_support::integration::sessions::AgentSessionLaunchUsecase;
use releashd::test_support::integration::sessions::AgentSessionLaunchUsecaseError;
use releashd::test_support::integration::sessions::AgentSessionLifecycle;
use releashd::test_support::integration::sessions::AgentSessionProcessExitOutcome;
use releashd::test_support::integration::sessions::AgentSessionRecoveryResult;
use releashd::test_support::integration::sessions::AgentSessionUsecase;
use releashd::test_support::integration::sessions::AgentSessionUsecaseError;
use releashd::test_support::integration::sessions::ManagedPtyPresence;
use releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError;
use releashd::test_support::integration::sessions::StartedExecutionTreeRegistrationError;
use releashd::test_support::integration::sessions::{launch_with_options, InitialSessionLaunch};
use releashd::test_support::integration::workflow::{node_session_launch, SessionSpec};
use releashd::test_support::integration::workspace::WorkspaceIdentity;

use releashd::test_support::integration::sessions::{
    captured_terminal_spawn_failure, hook_health_usecase, provider_runtime, session_location,
    started_execution_trees, workflow_location, BlockingLaunchTerminal,
    FailingFirstLifecycleEvents, FixedAvailability, FixedHistory, RecordingLaunchGateway,
    RecordingLifecycleEvents, RecordingStartedExecutionTrees, RecordingTerminal,
};

#[tokio::test]
pub async fn test_履歴再開_実行木の登録に失敗したら作成を取り消す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(store),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let launch_gateway = Arc::new(RecordingLaunchGateway::default());
    let terminal = Arc::new(RecordingTerminal::default());
    let execution_trees = Arc::new(RecordingStartedExecutionTrees {
        failure: Some(StartedExecutionTreeRegistrationError::Unavailable),
        ..RecordingStartedExecutionTrees::default()
    });
    let usecase = AgentSessionLaunchUsecase::new(
std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
sessions.clone(),
Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            Arc::new(RecordingLifecycleEvents::default()),
        )),
provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            launch_gateway.clone(),
            terminal.clone(),
        ),
Arc::new(FixedHistory {
            entries: vec![AgentSessionHistoryMetadata {
                provider: ProviderKind::Codex,
                provider_session_id: "provider-registration-failure".to_string(),
                worktree_path: "/repo/worktree".to_string(),
                updated_at_ms: 10,
            }],
        }),
hook_health_usecase(),
execution_trees.clone(),
tokio::sync::mpsc::unbounded_channel().0, releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
);

    // When
    let error = usecase
        .resume_history(AgentSessionHistoryResumeRequest {
            workspace: WorkspaceIdentity::new("/repo"),
            worktree_path: "/repo/worktree".to_string(),
            provider: ProviderKind::Codex,
            provider_session_id: "provider-registration-failure".to_string(),
            rows: 24,
            cols: 80,
            caller_request_id: "history-registration-failure".to_string(),
        })
        .await
        .unwrap_err();

    // Then
    assert_eq!(error, AgentSessionLaunchUsecaseError::StorageUnavailable);
    let expected_id = execution_trees.tree_ids.lock().unwrap()[0].clone();
    assert!(sessions.find(&expected_id).await.unwrap().is_none());

    assert!(launch_gateway.launches.lock().unwrap().is_empty());
    assert!(launch_gateway.cleanups.lock().unwrap().is_empty());
    assert!(terminal.spawns.lock().unwrap().is_empty());
    assert_eq!(*terminal.deletes.lock().unwrap(), 0);
}

#[tokio::test]
pub async fn test_履歴再開_同じ要求の再送では既存の会話を選ぶ() {
    // Given: provider history に再開対象が存在する
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                store.clone(),
            ),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let lifecycle_events = Arc::new(RecordingLifecycleEvents::default());
    let terminal = Arc::new(RecordingTerminal::default());
    let usecase = AgentSessionLaunchUsecase::new(
std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
sessions,
Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            lifecycle_events,
        )),
provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            Arc::new(RecordingLaunchGateway::default()),
            terminal.clone(),
        ),
Arc::new(FixedHistory {
            entries: vec![AgentSessionHistoryMetadata {
                provider: ProviderKind::Claude,
                provider_session_id: "provider-history-idempotent".to_string(),
                worktree_path: directory.path().to_str().unwrap().to_string(),
                updated_at_ms: 10,
            }],
        }),
hook_health_usecase(),
started_execution_trees(),
tokio::sync::mpsc::unbounded_channel().0, releashd::test_support::integration::workspace::SqliteWorkspaceTreeRepository::new(store.clone(), std::sync::Arc::new(FailureRecordStore::default())),releashd::test_support::integration::workspace::test_session_tabs(),
        Arc::new(RepositoryIsolatedWorktreeGateway),
);
    let request = AgentSessionHistoryResumeRequest {
        workspace: WorkspaceIdentity::new(directory.path().to_str().unwrap()),
        worktree_path: directory.path().to_str().unwrap().to_string(),
        provider: ProviderKind::Claude,
        provider_session_id: "provider-history-idempotent".to_string(),
        rows: 24,
        cols: 80,
        caller_request_id: "history-resume-idempotent".to_string(),
    };

    // When: 同じ履歴 resume 要求を二度送る
    let first = usecase.resume_history(request.clone()).await.unwrap();
    let second = usecase.resume_history(request.clone()).await.unwrap();

    // Then: どちらも caller request から導出した同じ既存 Session を返す
    let AgentSessionHistoryResumeOutcome::Open(first) = first else {
        panic!("first history resume must keep the session open");
    };
    let AgentSessionHistoryResumeOutcome::Open(second) = second else {
        panic!("repeated history resume must keep the session open");
    };
    let expected_id = releashd::test_support::integration::sessions::launch_resource_id(
        "agent-session",
        &request.caller_request_id,
    )
    .unwrap();
    assert_eq!(first.session().id(), expected_id);
    assert_eq!(second.session().id(), expected_id);
    assert_eq!(
        second.session().provider_session_id(),
        Some(request.provider_session_id.as_str())
    );
    assert_eq!(terminal.spawns.lock().unwrap().len(), 2);
    let selected = Arc::new(usecase)
        .resume_history_selection(request)
        .await
        .unwrap();
    assert_eq!(selected.0, expected_id);
    assert_eq!(selected.1.id, expected_id);
}

#[tokio::test]
pub async fn test_履歴再開_端末の起動に失敗しても新しい会話の識別子を保持する() {
    // Given
    install_capturing_logger();
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                store.clone(),
            ),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(
            releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
        ),
        Arc::new(RecordingLifecycleEvents::default()),
    ));
    let availability = Arc::new(FixedAvailability {
        available: true,
        checks: Mutex::new(Vec::new()),
    });
    let launch_gateway = Arc::new(RecordingLaunchGateway::default());
    let terminal = Arc::new(RecordingTerminal::default());
    *terminal.spawn_error.lock().unwrap() = Some(ProviderAgentTerminalGatewayError::Technical(
        releashd::test_support::integration::platform::TechnicalFailure {
            nature: releashd::test_support::integration::platform::TechnicalFailureNature::Other,
            message: "checkpoint restore failed".to_string(),
        },
    ));
    let hook_health = hook_health_usecase();
    let execution_trees = started_execution_trees();
    let usecase = AgentSessionLaunchUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
        sessions.clone(),
        lifecycle,
        provider_runtime(availability, launch_gateway.clone(), terminal),
        Arc::new(FixedHistory {
            entries: vec![AgentSessionHistoryMetadata {
                provider: ProviderKind::Codex,
                provider_session_id: "provider-history-1".to_string(),
                worktree_path: directory.path().to_str().unwrap().to_string(),
                updated_at_ms: 10,
            }],
        }),
        hook_health,
        execution_trees.clone(),
        tokio::sync::mpsc::unbounded_channel().0,
        releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        releashd::test_support::integration::workspace::test_session_tabs(),
        Arc::new(RepositoryIsolatedWorktreeGateway),
    );

    // When
    let outcome = usecase
        .resume_history(AgentSessionHistoryResumeRequest {
            workspace: WorkspaceIdentity::new(directory.path().to_str().unwrap()),
            worktree_path: directory.path().to_str().unwrap().to_string(),
            provider: ProviderKind::Codex,
            provider_session_id: "provider-history-1".to_string(),
            rows: 24,
            cols: 80,
            caller_request_id: "history-resume-1".to_string(),
        })
        .await
        .unwrap();

    // Then
    let expected_id = match outcome {
        AgentSessionHistoryResumeOutcome::Paused(session) => session.session().id().to_string(),
        AgentSessionHistoryResumeOutcome::Open(_) => panic!("expected paused session"),
    };
    let saved = sessions.find(&expected_id).await.unwrap().unwrap();
    assert_eq!(saved.session().lifecycle(), AgentSessionLifecycle::Paused);
    assert_eq!(
        saved.session().provider_session_id(),
        Some("provider-history-1")
    );
    assert_eq!(
        launch_gateway.launches.lock().unwrap().as_slice(),
        &[
            releashd::test_support::integration::sessions::resume_launch("provider-history-1")
                .unwrap()
        ]
    );
    assert_eq!(
        launch_gateway.cleanups.lock().unwrap().as_slice(),
        std::slice::from_ref(&expected_id)
    );
    assert_eq!(
        execution_trees.tree_ids.lock().unwrap().as_slice(),
        std::slice::from_ref(&expected_id)
    );
    let record = captured_terminal_spawn_failure(&expected_id).unwrap();
    assert!(record.ends_with("checkpoint restore failed"));
}

#[tokio::test]
pub async fn test_履歴再開_ライフサイクルの準備に失敗したら一時停止する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                store.clone(),
            ),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(
            releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
        ),
        Arc::new(FailingFirstLifecycleEvents::default()),
    ));
    let usecase = AgentSessionLaunchUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
        sessions.clone(),
        lifecycle,
        provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            Arc::new(RecordingLaunchGateway::default()),
            Arc::new(RecordingTerminal::default()),
        ),
        Arc::new(FixedHistory {
            entries: vec![AgentSessionHistoryMetadata {
                provider: ProviderKind::Codex,
                provider_session_id: "provider-history-arm-failure".to_string(),
                worktree_path: "/repo/worktree".to_string(),
                updated_at_ms: 10,
            }],
        }),
        hook_health_usecase(),
        started_execution_trees(),
        tokio::sync::mpsc::unbounded_channel().0,
        releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
    );

    // When
    let outcome = usecase
        .resume_history(AgentSessionHistoryResumeRequest {
            workspace: WorkspaceIdentity::new("/repo"),
            worktree_path: "/repo/worktree".to_string(),
            provider: ProviderKind::Codex,
            provider_session_id: "provider-history-arm-failure".to_string(),
            rows: 24,
            cols: 80,
            caller_request_id: "history-arm-failure".to_string(),
        })
        .await
        .unwrap();

    // Then
    let expected_id = match outcome {
        AgentSessionHistoryResumeOutcome::Paused(session) => session.session().id().to_string(),
        AgentSessionHistoryResumeOutcome::Open(_) => panic!("expected paused session"),
    };
    let saved = sessions.find(&expected_id).await.unwrap().unwrap();
    assert_eq!(saved.session().lifecycle(), AgentSessionLifecycle::Paused);
    assert_eq!(
        saved.session().provider_session_id(),
        Some("provider-history-arm-failure")
    );
}

fn durable_usecase(
    directory: &tempfile::TempDir,
) -> (
    Arc<releashd::test_support::integration::persistence::LocalEventStore>,
    AgentSessionUsecase,
) {
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let repository = Arc::new(
        releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
            store.clone(),
        ),
    );
    (
        store,
        test_sessions(repository, Arc::default(), Arc::default(), Arc::default()),
    )
}

#[tokio::test]
pub async fn test_会話の永続化_終了と再開とアーカイブを経て削除する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let (store, usecase) = durable_usecase(&directory);
    usecase
        .create(
            "agent-session-1",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Claude,
            session_location("agent-session-1"),
            "create-1",
        )
        .await
        .unwrap();
    usecase
        .associate_provider_session("agent-session-1", "claude-session-1", None, "associate-1")
        .await
        .unwrap();

    // When
    assert_eq!(
        usecase
            .observe_process_exit("agent-session-1", None, Some(0), "exit-1")
            .await
            .unwrap(),
        AgentSessionProcessExitOutcome::Paused
    );
    // Then
    assert_eq!(
        usecase
            .find("agent-session-1")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Paused
    );
    usecase
        .complete_resume(
            "agent-session-1",
            &releashd::test_support::integration::sessions::authorized_resume(
                usecase
                    .find("agent-session-1")
                    .await
                    .unwrap()
                    .unwrap()
                    .session(),
            ),
            AgentSessionRecoveryResult::Failed,
            "resume-failed-1",
        )
        .await
        .unwrap();
    assert_eq!(
        usecase
            .find("agent-session-1")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Paused
    );
    usecase
        .complete_resume(
            "agent-session-1",
            &releashd::test_support::integration::sessions::authorized_resume(
                usecase
                    .find("agent-session-1")
                    .await
                    .unwrap()
                    .unwrap()
                    .session(),
            ),
            AgentSessionRecoveryResult::Succeeded,
            "resume-success-1",
        )
        .await
        .unwrap();
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&store, "agent-session-1")
            .await
            .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &records[0].meta,
        &releashd::test_support::integration::workflow::NodeFact::ArchiveRequested(
            releashd::test_support::integration::workflow::ArchiveRequestedFact {
                archived_at: 1.0,
            },
        ),
        1_000,
    )
    .await
    .unwrap();
    usecase.delete("agent-session-1", "delete-1").await.unwrap();
    assert!(usecase.find("agent-session-1").await.unwrap().is_none());
}

#[tokio::test]
pub async fn test_会話の回収_端末の不在が確定した場合だけ未紐付けの会話を削除する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let (_store, usecase) = durable_usecase(&directory);
    usecase
        .create(
            "agent-session-gc",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            session_location("agent-session-gc"),
            "create-gc",
        )
        .await
        .unwrap();

    // When
    assert_eq!(
        usecase
            .garbage_collect(
                "agent-session-gc",
                ManagedPtyPresence::Unknown,
                "gc-unknown"
            )
            .await
            .unwrap_err(),
        AgentSessionUsecaseError::InvalidOperation
    );
    usecase
        .garbage_collect(
            "agent-session-gc",
            ManagedPtyPresence::ConfirmedAbsent,
            "gc-confirmed",
        )
        .await
        .unwrap();
    // Then
    assert!(usecase.find("agent-session-gc").await.unwrap().is_none());
}

#[tokio::test]
pub async fn test_ワークフロー起動_紐付けの後に初回指示付きで端末を起動する() {
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                store.clone(),
            ),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let launch_gateway = Arc::new(RecordingLaunchGateway::default());
    let terminal = Arc::new(RecordingTerminal::default());
    let usecase = AgentSessionLaunchUsecase::new(
std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
sessions,
Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            Arc::new(RecordingLifecycleEvents::default()),
        )),
provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            launch_gateway.clone(),
            terminal.clone(),
        ),
Arc::new(FixedHistory { entries: Vec::new() }),
hook_health_usecase(),
started_execution_trees(),
tokio::sync::mpsc::unbounded_channel().0, releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
);

    // Given
    let launched = usecase
        .prepare_workflow_node(&node_session_launch(
            &SessionSpec {
                provider: ProviderKind::Codex,
                ..Default::default()
            },
            "/repo",
            "/repo/worktree",
            "00000000-0000-4000-8000-000000000001",
            "node-1",
            "Implement the workflow node.",
        ))
        .await
        .unwrap();

    assert_eq!(
        launch_gateway.launches.lock().unwrap().as_slice(),
        &[launch_with_options(
            InitialSessionLaunch::new_with_initial_instruction("Implement the workflow node.")
                .unwrap(),
            Default::default()
        )]
    );
    assert!(terminal.spawns.lock().unwrap().is_empty());

    // When
    let created = usecase
        .activate_workflow_node(launched.session_id(), "node-1")
        .await
        .unwrap();
    // Then
    assert!(created.session().initial_instruction_admitted());
    assert_eq!(
        created.session().tree_location(),
        &workflow_location("00000000-0000-4000-8000-000000000001", "node-1")
    );
    {
        let spawns = terminal.spawns.lock().unwrap();
        assert_eq!(spawns.len(), 1);
        assert_eq!((spawns[0].rows, spawns[0].cols), (24, 80));
    }
    usecase
        .release_activated_workflow_node(launched.session_id())
        .await;
    assert_eq!(
        usecase
            .rollback_workflow_node(launched.session_id(), "node-1")
            .await,
        Err(AgentSessionLaunchUsecaseError::InvalidInput)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
pub async fn test_ワークフロー起動_別の会話の起動完了を待たない() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(store),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let (entered_sender, entered_receiver) = tokio::sync::oneshot::channel();
    let (release_sender, release_receiver) = mpsc::channel();
    let terminal = Arc::new(BlockingLaunchTerminal {
        presence: Mutex::new(ManagedPtyPresence::ConfirmedAbsent),
        spawn_entered: Mutex::new(Some(entered_sender)),
        spawn_release: Mutex::new(Some(release_receiver)),
        spawns: AtomicUsize::new(0),
        deletes: Mutex::new(0),
    });
    let usecase = Arc::new(AgentSessionLaunchUsecase::new(
std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
sessions,
Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            Arc::new(RecordingLifecycleEvents::default()),
        )),
provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            Arc::new(RecordingLaunchGateway::default()),
            terminal.clone(),
        ),
Arc::new(FixedHistory { entries: Vec::new() }),
hook_health_usecase(),
started_execution_trees(),
tokio::sync::mpsc::unbounded_channel().0, releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
));
    let first = usecase
        .prepare_workflow_node(&node_session_launch(
            &SessionSpec {
                provider: ProviderKind::Claude,
                ..Default::default()
            },
            "/repo",
            "/repo/worktree-first",
            "00000000-0000-4000-8000-000000000002",
            "node-first",
            "Implement first.",
        ))
        .await
        .unwrap();
    let second = usecase
        .prepare_workflow_node(&node_session_launch(
            &SessionSpec {
                provider: ProviderKind::Claude,
                ..Default::default()
            },
            "/repo",
            "/repo/worktree-second",
            "00000000-0000-4000-8000-000000000002",
            "node-second",
            "Implement second.",
        ))
        .await
        .unwrap();

    let first_session_id = first.session_id().to_string();
    let first_usecase = Arc::clone(&usecase);
    let first_activation = tokio::spawn(async move {
        first_usecase
            .activate_workflow_node(&first_session_id, "node-first")
            .await
    });
    tokio::time::timeout(Duration::from_secs(1), entered_receiver)
        .await
        .unwrap_or_else(|_| {
            panic!(
                "PTY起動開始を待機中に期限切れ。起動通知は未受信、起動回数={}",
                terminal.spawns.load(Ordering::SeqCst)
            )
        })
        .expect("PTY起動の通知前に送信側が終了した");
    let second_session_id = second.session_id().to_string();
    let second_usecase = Arc::clone(&usecase);
    let mut second_activation = tokio::spawn(async move {
        second_usecase
            .activate_workflow_node(&second_session_id, "node-second")
            .await
    });
    // When
    let second_result = tokio::time::timeout(Duration::from_secs(5), &mut second_activation).await;
    release_sender.send(()).unwrap();
    first_activation.await.unwrap().unwrap();

    // Then
    match second_result {
        Ok(result) => {
            result.unwrap().unwrap();
        }
        Err(_) => {
            second_activation.await.unwrap().unwrap();
            panic!("最初のPTY起動を止めた間に別sessionのactivateが完了しなかった。期限時点で完了通知は未受信");
        }
    }
    assert_eq!(terminal.spawns.load(Ordering::SeqCst), 2);
}

#[tokio::test]
pub async fn test_ワークフロー起動_起動後に取り消すと資源を解放する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(store),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let lifecycle_events = Arc::new(RecordingLifecycleEvents::default());
    let launch_gateway = Arc::new(RecordingLaunchGateway::default());
    let terminal = Arc::new(RecordingTerminal::default());
    let usecase = AgentSessionLaunchUsecase::new(
std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
sessions,
Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            lifecycle_events.clone(),
        )),
provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            launch_gateway.clone(),
            terminal.clone(),
        ),
Arc::new(FixedHistory { entries: Vec::new() }),
hook_health_usecase(),
started_execution_trees(),
tokio::sync::mpsc::unbounded_channel().0, releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
);
    let launched = usecase
        .prepare_workflow_node(&node_session_launch(
            &SessionSpec {
                provider: ProviderKind::Claude,
                ..Default::default()
            },
            "/repo",
            "/repo/worktree",
            "00000000-0000-4000-8000-000000000003",
            "node-rollback",
            "Implement rollback.",
        ))
        .await
        .unwrap();
    usecase
        .activate_workflow_node(launched.session_id(), "node-rollback")
        .await
        .unwrap();

    // When
    usecase
        .rollback_workflow_node(launched.session_id(), "node-rollback")
        .await
        .unwrap();

    // Then
    assert_eq!(*terminal.deletes.lock().unwrap(), 1);
    assert_eq!(
        launch_gateway.cleanups.lock().unwrap().as_slice(),
        &[launched.session_id().to_string()]
    );
    assert!(lifecycle_events.events.lock().unwrap().iter().any(|event| {
        matches!(
            event.clone().into_parts().1,
            releashd::test_support::integration::providers::ProviderLifecycleEvent::BindingExpired { .. }
        )
    }));
}

#[tokio::test]
pub async fn test_会話の起動_端末起動失敗時に会話と起動資源を片付ける() {
    // Given
    install_capturing_logger();
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                store.clone(),
            ),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let launch_gateway = Arc::new(RecordingLaunchGateway::default());
    let terminal = Arc::new(RecordingTerminal::default());
    *terminal.spawn_error.lock().unwrap() = Some(ProviderAgentTerminalGatewayError::Technical(
        releashd::test_support::integration::platform::TechnicalFailure {
            nature: releashd::test_support::integration::platform::TechnicalFailureNature::Other,
            message: "openpty failed".to_string(),
        },
    ));
    let hook_health = hook_health_usecase();
    let execution_trees = started_execution_trees();
    let usecase = AgentSessionLaunchUsecase::new(
std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
sessions.clone(),
Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            Arc::new(RecordingLifecycleEvents::default()),
        )),
provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            launch_gateway.clone(),
            terminal,
        ),
Arc::new(FixedHistory { entries: Vec::new() }),
hook_health,
execution_trees.clone(),
tokio::sync::mpsc::unbounded_channel().0, releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
);

    // When
    let result = usecase
        .launch_standalone(AgentSessionLaunchRequest {
            pane: None,
            workspace: WorkspaceIdentity::new("/repo"),
            worktree_path: "/repo/worktree".to_string(),
            provider: ProviderKind::Codex,
            rows: 24,
            cols: 80,
            caller_request_id: "failed-launch-1".to_string(),
        })
        .await;

    // Then
    assert_eq!(
        result.unwrap_err(),
        AgentSessionLaunchUsecaseError::Terminal(ProviderAgentTerminalGatewayError::Technical(
            releashd::test_support::integration::platform::TechnicalFailure {
                nature:
                    releashd::test_support::integration::platform::TechnicalFailureNature::Other,
                message: "openpty failed".to_string()
            }
        ))
    );
    let expected_id = launch_gateway.cleanups.lock().unwrap()[0].clone();
    assert!(sessions.find(&expected_id).await.unwrap().is_none());
    assert_eq!(
        launch_gateway.cleanups.lock().unwrap().as_slice(),
        std::slice::from_ref(&expected_id)
    );

    let record = captured_terminal_spawn_failure(&expected_id).unwrap();
    assert!(record.ends_with("openpty failed"));
}

#[tokio::test]
pub async fn test_セッション起動_端末削除に失敗しても後始末を続け準備または起動の一次原因を返す() {
    for (prepare, request_id) in [
        (true, "rollback-delete-failure-1"),
        (false, "rollback-spawn-delete-failure-1"),
    ] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let store = releashd::test_support::integration::persistence::LocalEventStore::open(
            releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ),
        )
        .unwrap();
        let sessions = Arc::new(test_sessions(
            Arc::new(
                releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                    store.clone(),
                ),
            ),
            Arc::default(),
            Arc::default(),
            Arc::default(),
        ));
        let launch_gateway = Arc::new(RecordingLaunchGateway::default());
        let terminal = Arc::new(RecordingTerminal::default());
        if prepare {
            *launch_gateway.fail_prepare.lock().unwrap() = true;
        } else {
            *terminal.spawn_error.lock().unwrap() = Some(ProviderAgentTerminalGatewayError::Technical(
        releashd::test_support::integration::platform::TechnicalFailure {
            nature: releashd::test_support::integration::platform::TechnicalFailureNature::Other,
            message: "openpty failed".to_string(),
        },
    ));
        }
        *terminal.fail_delete.lock().unwrap() = true;
        let execution_trees = started_execution_trees();
        let usecase = AgentSessionLaunchUsecase::new(
std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
sessions.clone(),
Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            Arc::new(RecordingLifecycleEvents::default()),
        )),
provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            launch_gateway.clone(),
            terminal.clone(),
        ),
Arc::new(FixedHistory {
            entries: Vec::new(),
        }),
hook_health_usecase(),
execution_trees.clone(),
tokio::sync::mpsc::unbounded_channel().0, releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
);

        // When
        let result = usecase
            .launch_standalone(AgentSessionLaunchRequest {
                pane: None,
                workspace: WorkspaceIdentity::new("/repo"),
                worktree_path: "/repo/worktree".to_string(),
                provider: ProviderKind::Codex,
                rows: 24,
                cols: 80,
                caller_request_id: request_id.to_string(),
            })
            .await;

        // Then
        assert_eq!(
            result.unwrap_err(),
            if prepare {
                AgentSessionLaunchUsecaseError::Launch(
            releashd::test_support::integration::sessions::ProviderAgentLaunchGatewayError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::Transient,
                    message: "unavailable".into()
                }
            )
        )
            } else {
                AgentSessionLaunchUsecaseError::Terminal(ProviderAgentTerminalGatewayError::Technical(
            releashd::test_support::integration::platform::TechnicalFailure {
                nature:
                    releashd::test_support::integration::platform::TechnicalFailureNature::Other,
                message: "openpty failed".to_string()
            }
        ))
            }
        );
        assert_eq!(*terminal.deletes.lock().unwrap(), 1);
        let expected_id = launch_gateway.cleanups.lock().unwrap()[0].clone();
        assert_eq!(
            launch_gateway.cleanups.lock().unwrap().as_slice(),
            std::slice::from_ref(&expected_id)
        );

        assert!(sessions.find(&expected_id).await.unwrap().is_none());
    }
}

#[tokio::test]
pub async fn test_session選択_欠落はcorruptとしqueryの技術的性質を保持する() {
    use releashd::test_support::integration::platform::LocalEventQueryError;
    use releashd::test_support::integration::platform::TechnicalFailure;
    use releashd::test_support::integration::platform::TechnicalFailureNature;
    use releashd::test_support::integration::workspace::WorkspaceTreeNode;
    use releashd::test_support::integration::workspace::WorkspaceTreeRepository;
    struct Trees(Option<LocalEventQueryError>);
    #[async_trait::async_trait]
    impl WorkspaceTreeRepository for Trees {
        async fn load_all_trees(
            &self,
        ) -> Result<
            (
                Vec<releashd::test_support::integration::workspace::WorkspaceTree>,
                Vec<(
                    String,
                    releashd::test_support::integration::workflow::WorkflowError,
                )>,
            ),
            releashd::test_support::integration::workflow::WorkflowError,
        > {
            panic!("unexpected overview read")
        }

        async fn load_trees(
            &self,
            _: &[WorkspaceIdentity],
        ) -> Vec<
            Result<
                releashd::test_support::integration::workspace::WorkspaceTree,
                releashd::test_support::integration::workflow::WorkflowError,
            >,
        > {
            panic!("unexpected tree read")
        }
        async fn load_node(
            &self,
            _: &WorkspaceIdentity,
            _: &str,
        ) -> Result<Option<WorkspaceTreeNode>, LocalEventQueryError> {
            panic!("unexpected node read")
        }
        async fn load_execution_tree(
            &self,
            _: &releashd::test_support::integration::workspace::WorkspaceIdentity,
            _: &str,
        ) -> Result<
            Option<releashd::test_support::integration::workspace::WorkspaceTree>,
            releashd::test_support::integration::workflow::WorkflowError,
        > {
            Ok(None)
        }

        async fn load_node_by_session_id(
            &self,
            workspace: &WorkspaceIdentity,
            id: &str,
        ) -> Result<Option<WorkspaceTreeNode>, LocalEventQueryError> {
            assert_eq!(workspace.as_str(), "/repo");
            assert!(!id.is_empty());
            match &self.0 {
                Some(error) => Err(error.clone()),
                None => Ok(None),
            }
        }
    }
    let mut cases = vec![
        (None, AgentSessionLaunchUsecaseError::Corrupt),
        (
            Some(LocalEventQueryError::QueryBusy),
            AgentSessionLaunchUsecaseError::Store(LocalEventQueryError::QueryBusy.into()),
        ),
    ];
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let failure = TechnicalFailure {
            nature,
            message: "query failed".into(),
        };
        cases.push((
            Some(LocalEventQueryError::Technical(failure.clone())),
            AgentSessionLaunchUsecaseError::Technical(failure),
        ));
    }
    for (error, expected) in cases {
        // Given: provider history に再開対象が存在する
        let directory = tempfile::tempdir().unwrap();
        let store = releashd::test_support::integration::persistence::LocalEventStore::open(
            releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
                directory.path().to_path_buf(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ),
        )
        .unwrap();
        let sessions = Arc::new(test_sessions(
            Arc::new(
                releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                    store.clone(),
                ),
            ),
            Arc::default(),
            Arc::default(),
            Arc::default(),
        ));
        let lifecycle_events = Arc::new(RecordingLifecycleEvents::default());
        let terminal = Arc::new(RecordingTerminal::default());
        let usecase = AgentSessionLaunchUsecase::new(
std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
sessions,
Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            lifecycle_events,
        )),
provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            Arc::new(RecordingLaunchGateway::default()),
            terminal.clone(),
        ),
Arc::new(FixedHistory {
            entries: vec![AgentSessionHistoryMetadata {
                provider: ProviderKind::Claude,
                provider_session_id: "provider-history-idempotent".to_string(),
                worktree_path: "/repo/worktree".to_string(),
                updated_at_ms: 10,
            }],
        }),
hook_health_usecase(),
started_execution_trees(),
tokio::sync::mpsc::unbounded_channel().0, Arc::new(Trees(error.clone())),releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
);
        let request = AgentSessionHistoryResumeRequest {
            workspace: WorkspaceIdentity::new("/repo"),
            worktree_path: "/repo/worktree".to_string(),
            provider: ProviderKind::Claude,
            provider_session_id: "provider-history-idempotent".to_string(),
            rows: 24,
            cols: 80,
            caller_request_id: "history-resume-idempotent".to_string(),
        };

        // When
        let usecase = Arc::new(usecase);
        // Then
        assert_eq!(
            usecase
                .clone()
                .launch_standalone_selection(AgentSessionLaunchRequest {
                    pane: None,
                    workspace: WorkspaceIdentity::new("/repo"),
                    worktree_path: "/repo/worktree".into(),
                    provider: ProviderKind::Claude,
                    rows: 24,
                    cols: 80,
                    caller_request_id: "selection-create".into(),
                })
                .await
                .unwrap_err(),
            expected
        );
        assert_eq!(
            usecase.resume_history_selection(request).await.unwrap_err(),
            expected
        );
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub async fn test_会話の回収_端末の起動中は削除しない() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                store.clone(),
            ),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let provider_lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(
            releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
        ),
        Arc::new(RecordingLifecycleEvents::default()),
    ));
    let (entered_sender, entered_receiver) = tokio::sync::oneshot::channel();
    let (release_sender, release_receiver) = mpsc::channel();
    let terminal = Arc::new(BlockingLaunchTerminal {
        presence: Mutex::new(ManagedPtyPresence::ConfirmedAbsent),
        spawn_entered: Mutex::new(Some(entered_sender)),
        spawn_release: Mutex::new(Some(release_receiver)),
        spawns: AtomicUsize::new(0),
        deletes: Mutex::new(0),
    });
    let launches = Arc::new(RecordingLaunchGateway::default());
    let hook_health = hook_health_usecase();
    let launch = Arc::new(AgentSessionLaunchUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
        sessions.clone(),
        provider_lifecycle.clone(),
        provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            launches.clone(),
            terminal.clone(),
        ),
        Arc::new(FixedHistory {
            entries: Vec::new(),
        }),
        hook_health.clone(),
        started_execution_trees(),
        tokio::sync::mpsc::unbounded_channel().0,
        releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        releashd::test_support::integration::workspace::test_session_tabs(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
    ));
    let lifecycle = Arc::new(AgentSessionLifecycleUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
        sessions.clone(),
        provider_lifecycle,
        provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            launches.clone(),
            terminal.clone(),
        ),
        hook_health,
        releashd::test_support::integration::subscriptions::test_subscriptions(),
        started_execution_trees(),
        releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
    ));

    // When
    let launching = tokio::spawn(async move {
        launch
            .launch_standalone(AgentSessionLaunchRequest {
                pane: None,
                workspace: WorkspaceIdentity::new("/repo"),
                worktree_path: "/repo/worktree".to_string(),
                provider: ProviderKind::Claude,
                rows: 24,
                cols: 80,
                caller_request_id: "launch-gc".to_string(),
            })
            .await
    });
    tokio::time::timeout(Duration::from_secs(1), entered_receiver)
        .await
        .unwrap_or_else(|_| {
            panic!(
                "PTY起動開始を待機中に期限切れ。起動通知は未受信、起動回数={}",
                terminal.spawns.load(Ordering::SeqCst)
            )
        })
        .expect("PTY起動の通知前に送信側が終了した");
    let expected_id = launches.armed.lock().unwrap()[0]
        .scope()
        .agent_session_id()
        .to_string();
    let collecting = lifecycle.reconcile_garbage_collection(&expected_id, "gc-during-launch");
    tokio::pin!(collecting);
    let pending = futures_util::poll!(&mut collecting).is_pending();
    release_sender.send(()).unwrap();
    assert!(
        pending,
        "collecting completed before the blocked launch was released"
    );

    launching.await.unwrap().unwrap();
    // Then
    assert_eq!(
        collecting.await.unwrap(),
        releashd::test_support::integration::sessions::AgentSessionGarbageCollectionOutcome::Retained
    );
    assert!(sessions.find(&expected_id).await.unwrap().is_some());
    assert_eq!(*terminal.deletes.lock().unwrap(), 0);
}

#[tokio::test]
pub async fn test_履歴再開_タブ保存失敗でも一時停止する() {
    use releashd::test_support::integration::platform::{
        TechnicalFailure, TechnicalFailureNature, WorkspaceStateError,
    };
    use releashd::test_support::integration::repository::WorkspaceStateRepository;
    use releashd::test_support::integration::workspace::{
        MemoryWorkspaceStateRepository, SessionTabsUsecase, TestWorkspaceTreeRepository,
    };
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = releashd::test_support::integration::persistence::LocalEventStore::open(
        releashd::test_support::integration::persistence::LocalEventStoreConfig::production(
            directory.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ),
    )
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                store.clone(),
            ),
        ),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let workspace_states = Arc::new(MemoryWorkspaceStateRepository::default());
    *workspace_states.next_save_error.lock() =
        Some(WorkspaceStateError::Technical(TechnicalFailure {
            nature: TechnicalFailureNature::Other,
            message: "tab save failed".into(),
        }));
    let launch_gateway = Arc::new(RecordingLaunchGateway::default());
    let terminal = Arc::new(RecordingTerminal::default());
    let usecase = AgentSessionLaunchUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
        sessions.clone(),
        Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(
                releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway,
            ),
            Arc::new(RecordingLifecycleEvents::default()),
        )),
        provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Mutex::new(Vec::new()),
            }),
            launch_gateway.clone(),
            terminal.clone(),
        ),
        Arc::new(FixedHistory {
            entries: vec![AgentSessionHistoryMetadata {
                provider: ProviderKind::Codex,
                provider_session_id: "provider-history-tab-failure".to_string(),
                worktree_path: "/repo/worktree".to_string(),
                updated_at_ms: 10,
            }],
        }),
        hook_health_usecase(),
        started_execution_trees(),
        tokio::sync::mpsc::unbounded_channel().0,
        TestWorkspaceTreeRepository::new(),
        SessionTabsUsecase::new(
            workspace_states.clone(),
            TestWorkspaceTreeRepository::new(),
            releashd::test_support::integration::subscriptions::test_subscriptions(),
        ),
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
);

    // When
    let outcome = usecase
        .resume_history(AgentSessionHistoryResumeRequest {
            workspace: WorkspaceIdentity::new("/repo"),
            worktree_path: "/repo/worktree".to_string(),
            provider: ProviderKind::Codex,
            provider_session_id: "provider-history-tab-failure".to_string(),
            rows: 24,
            cols: 80,
            caller_request_id: "history-tab-failure".to_string(),
        })
        .await
        .unwrap();

    // Then
    let expected_id = match outcome {
        AgentSessionHistoryResumeOutcome::Paused(session) => session.session().id().to_string(),
        AgentSessionHistoryResumeOutcome::Open(_) => panic!("expected paused session"),
    };
    let saved = sessions.find(&expected_id).await.unwrap().unwrap();
    assert_eq!(saved.session().lifecycle(), AgentSessionLifecycle::Paused);
    assert_eq!(
        saved.session().provider_session_id(),
        Some("provider-history-tab-failure")
    );
    assert!(launch_gateway.launches.lock().unwrap().is_empty());
    assert!(terminal.spawns.lock().unwrap().is_empty());
    assert_eq!(workspace_states.read("/repo").await.unwrap().1, None);
}
