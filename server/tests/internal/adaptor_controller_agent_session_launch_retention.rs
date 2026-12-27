use releashd::test_support::integration::platform::FailureRecordStore;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::providers::ProviderLifecycleUsecase;
use releashd::test_support::integration::sessions::hook_health_usecase;
use releashd::test_support::integration::sessions::provider_runtime;
use releashd::test_support::integration::sessions::started_execution_trees;
use releashd::test_support::integration::sessions::test_sessions;
use releashd::test_support::integration::sessions::AgentSessionLaunchUsecase;
use releashd::test_support::integration::sessions::AgentSessionLaunchUsecaseError;
use releashd::test_support::integration::sessions::FixedAvailability;
use releashd::test_support::integration::sessions::FixedHistory;
use releashd::test_support::integration::sessions::RecordingLaunchGateway;
use releashd::test_support::integration::sessions::RecordingLifecycleEvents;
use releashd::test_support::integration::sessions::RecordingTerminal;
use releashd::test_support::integration::workflow::{node_session_launch, SessionSpec};
use std::sync::Arc;
use std::sync::Mutex;

#[tokio::test]
pub async fn test_workflow起動保持_偽の期限通知だけでactivated記録を消す() {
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
    let launch_gateway = Arc::new(RecordingLaunchGateway::default());
    let terminal = Arc::new(RecordingTerminal::default());
    let elapsed = Arc::new(tokio::sync::Notify::new());
    let armed = Arc::new(tokio::sync::Notify::new());
    let activated = releashd::test_support::integration::platform::run(Arc::new({
        let elapsed = elapsed.clone();
        let armed = armed.clone();
        move || {
            armed.notify_one();
            let elapsed = elapsed.clone();
            Box::pin(async move {
                elapsed.notified().await;
            })
        }
    }));
    let workspace_states = Arc::new(
        releashd::test_support::integration::platform::WorkspaceStateStore::with_store(
            store.clone(),
        ),
    );
    let session_tabs = releashd::test_support::integration::workspace::SessionTabsUsecase::new(
        workspace_states.clone(),
        releashd::test_support::integration::workspace::SqliteWorkspaceTreeRepository::new(
            store,
            std::sync::Arc::new(FailureRecordStore::default()),
        ),
        releashd::test_support::integration::subscriptions::test_subscriptions(),
    );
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
activated, releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(), session_tabs,
        std::sync::Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
);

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

    let usecase = Arc::new(usecase);
    usecase
        .activate_workflow_node(launched.session_id(), "node-1")
        .await
        .unwrap();
    use releashd::test_support::integration::repository::WorkspaceStateRepository;
    let (_, saved) = workspace_states.read("/repo").await.unwrap();
    let mut expected = releashd::test_support::integration::platform::WorkspaceState::default();
    expected.add_session_tab(launched.session_id(), "node-1", None, &[]);
    assert_eq!(saved, Some(expected));
    tokio::time::timeout(std::time::Duration::from_secs(10), armed.notified())
        .await
        .expect("起動保持の期限待ちが始まらない。最後の状態は armed 通知未受信");
    assert_eq!(Arc::strong_count(&usecase), 1);
    assert!(
        usecase
            .test_has_activated_launch(launched.session_id())
            .await
    );
    // When
    elapsed.notify_one();
    releashd::test_support::wait_until(
        std::time::Duration::from_secs(10),
        &format!("activated launch removed for {}", launched.session_id()),
        async || {
            usecase
                .test_has_activated_launch(launched.session_id())
                .await
        },
        |active| !*active,
    )
    .await;
    // Then
    assert_eq!(
        usecase
            .rollback_workflow_node(launched.session_id(), "node-1")
            .await,
        Err(AgentSessionLaunchUsecaseError::InvalidInput)
    );
}
