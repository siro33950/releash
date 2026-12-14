use releashd::test_support::integration::sessions::delegate_origin;
use releashd::test_support::integration::sessions::test_sessions;
use releashd::test_support::integration::sessions::workflow_location;
use releashd::test_support::integration::workflow::continuation;
use std::sync::Arc;
use std::sync::Mutex;

use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::sessions::AgentSessionInitialInstructionDeliveryOutcome;
use releashd::test_support::integration::sessions::AgentSessionInitialInstructionUsecase;
use releashd::test_support::integration::sessions::LocalAgentSessionRepository;
use releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError;
use releashd::test_support::integration::sessions::ProviderAgentTerminalInputGateway;
use releashd::test_support::integration::terminal::TerminalSurfaceOwner;
use releashd::test_support::integration::workflow::seed_workflow_session_facts;
use releashd::test_support::integration::workflow::WorkflowSessionFactSeed;
use releashd::test_support::integration::workspace::WorkspaceIdentity;

/// workflow engine が所有する実行木を模して、session が attach 済みの
/// node を持つ tree を node_events に seed する。
async fn seed_workflow_tree(
    store: &Arc<LocalEventStore>,
    tree_id: &str,
    node_execution_id: &str,
    session_id: &str,
    provider: ProviderKind,
) {
    seed_workflow_session_facts(
        store,
        WorkflowSessionFactSeed {
            workflow_name: "wf",
            request: "initial instruction",
            worktree_path: "/repo",
            provider,
            workflow_execution_id: tree_id,
            node_execution_id,
            session_id,
            // dispatch 前の未配送状態を検証する fixture。
            initial_instruction_admitted: false,
        },
    )
    .await
    .unwrap();
}

#[derive(Default)]
struct FailingTerminalInput {
    writes: Mutex<Vec<(TerminalSurfaceOwner, String)>>,
    write_observed: tokio::sync::Notify,
}

impl ProviderAgentTerminalInputGateway for FailingTerminalInput {
    fn write_instruction(
        &self,
        owner: &TerminalSurfaceOwner,
        input: &str,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        self.writes
            .lock()
            .unwrap()
            .push((owner.clone(), input.to_string()));
        self.write_observed.notify_one();
        Err(ProviderAgentTerminalGatewayError::Technical(
            releashd::test_support::integration::platform::TechnicalFailure {
                nature:
                    releashd::test_support::integration::platform::TechnicalFailureNature::Transient,
                message: "unavailable".into(),
            },
        ))
    }
}

#[tokio::test]
pub async fn test_agent_session_continuation_session操作lock解放後に送る() {
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(LocalAgentSessionRepository::new(store.clone())),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    seed_workflow_tree(
        &store,
        "workflow-execution-1",
        "node-execution-1",
        "agent-workflow-locked",
        ProviderKind::Claude,
    )
    .await;
    sessions
        .create(
            "agent-workflow-locked",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Claude,
            workflow_location("workflow-execution-1", "node-execution-1"),
            "create-workflow-locked",
        )
        .await
        .unwrap();
    let terminal = Arc::new(FailingTerminalInput::default());
    let usecase = Arc::new(AgentSessionInitialInstructionUsecase::new(
        sessions.clone(),
        terminal.clone(),
    ));
    let operation = sessions
        .lock_operation("agent-workflow-locked")
        .await
        .unwrap();
    let dispatch = tokio::spawn({
        let usecase = usecase.clone();
        async move {
            usecase
                .dispatch_continuation(&continuation(
                    "agent-workflow-locked",
                    delegate_origin("node-execution-1", "dispatch-locked"),
                    "initial instruction",
                ))
                .await
        }
    });

    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(100),
            terminal.write_observed.notified(),
        )
        .await
        .is_err(),
        "同じAgentSessionの操作lock中に初期指示を書き込んではならない"
    );

    drop(operation);
    assert_eq!(
        dispatch.await.unwrap().unwrap(),
        AgentSessionInitialInstructionDeliveryOutcome::DeliveryUnknown
    );
}

#[derive(Default)]
struct ContinuationTerminalInput {
    writes: Mutex<Vec<(TerminalSurfaceOwner, String)>>,
    fail: bool,
}

impl ProviderAgentTerminalInputGateway for ContinuationTerminalInput {
    fn write_instruction(
        &self,
        owner: &TerminalSurfaceOwner,
        input: &str,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        self.writes
            .lock()
            .unwrap()
            .push((owner.clone(), input.into()));
        if self.fail {
            return Err(ProviderAgentTerminalGatewayError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::Transient,
                    message: "unavailable".into(),
                },
            ));
        }
        Ok(())
    }
}

#[tokio::test]
pub async fn test_delegate_続行指示は識別子ごとに一度だけ送り再送は受理済みとして書かない() {
    use releashd::test_support::integration::sessions::AgentSessionInitialInstructionError;
    use releashd::test_support::integration::sessions::AgentSessionInitialInstructionOutcome;
    for fail in [false, true] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let sessions = Arc::new(test_sessions(
            Arc::new(LocalAgentSessionRepository::new(store.clone())),
            Arc::default(),
            Arc::default(),
            Arc::default(),
        ));
        seed_workflow_tree(&store, "tree", "node", "agent", ProviderKind::Codex).await;
        sessions
            .create(
                "agent",
                WorkspaceIdentity::new("/repo"),
                "/repo/worktree",
                ProviderKind::Codex,
                workflow_location("tree", "node"),
                "create",
            )
            .await
            .unwrap();
        let terminal = Arc::new(ContinuationTerminalInput {
            fail,
            ..Default::default()
        });
        let usecase =
            AgentSessionInitialInstructionUsecase::new(sessions.clone(), terminal.clone());
        // When / Then
        assert_eq!(
            usecase
                .dispatch_continuation(&continuation(
                    "agent",
                    delegate_origin("node", "child-1"),
                    " \n"
                ))
                .await,
            Err(AgentSessionInitialInstructionError::InvalidInput)
        );
        assert!(
            releashd::test_support::integration::workflow::NodeExecutionId::new(" ".into())
                .is_err()
        );
        assert_eq!(
            usecase
                .dispatch_continuation(&continuation(
                    "missing",
                    delegate_origin("node", "child-1"),
                    "continue"
                ))
                .await,
            Err(AgentSessionInitialInstructionError::NotFound)
        );
        let first_delivery = if fail {
            AgentSessionInitialInstructionDeliveryOutcome::DeliveryUnknown
        } else {
            AgentSessionInitialInstructionDeliveryOutcome::Delivered
        };
        assert_eq!(
            usecase
                .dispatch_continuation(&continuation(
                    "agent",
                    delegate_origin("node", "child-1"),
                    "first\n"
                ))
                .await
                .unwrap(),
            first_delivery
        );
        assert_eq!(
            usecase
                .dispatch_continuation(&continuation(
                    "agent",
                    delegate_origin("node", "child-2"),
                    "second\r\n"
                ))
                .await
                .unwrap(),
            first_delivery
        );
        assert_eq!(
            usecase
                .dispatch_continuation(&continuation(
                    "agent",
                    delegate_origin("node", "child-1"),
                    "first again\n"
                ))
                .await
                .unwrap(),
            AgentSessionInitialInstructionDeliveryOutcome::AlreadyDispatched
        );
        {
            let writes = terminal.writes.lock().unwrap();
            assert_eq!(writes.len(), 2);
            assert_eq!(
                writes[0].0,
                TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent").unwrap()
            );
            assert_eq!(writes[1].0, writes[0].0);
            assert_eq!(writes[0].1, "first\n");
            assert_eq!(writes[1].1, "second\r\n");
        }
        // 受理は terminal への書き込み結果によらず永続化され、再読込後も同じ識別子を拒む。
        let reloaded = test_sessions(
            Arc::new(LocalAgentSessionRepository::new(store.clone())),
            Arc::default(),
            Arc::default(),
            Arc::default(),
        );
        assert_eq!(
            reloaded
                .admit_continuation(&continuation(
                    "agent",
                    delegate_origin("node", "child-1"),
                    "continue"
                ))
                .await
                .unwrap(),
            AgentSessionInitialInstructionOutcome::AlreadyAdmitted
        );
        assert_eq!(
            reloaded
                .admit_continuation(&continuation(
                    "agent",
                    delegate_origin("node", "child-3"),
                    "continue"
                ))
                .await
                .unwrap(),
            AgentSessionInitialInstructionOutcome::Admitted
        );
    }
}

#[tokio::test]
pub async fn test_terminal投入_継続指示は包まずそのまま一回渡す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(LocalAgentSessionRepository::new(store.clone())),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    seed_workflow_tree(&store, "tree", "node", "agent", ProviderKind::Codex).await;
    sessions
        .create(
            "agent",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            workflow_location("tree", "node"),
            "create",
        )
        .await
        .unwrap();
    let terminal = Arc::new(ContinuationTerminalInput::default());
    let usecase = AgentSessionInitialInstructionUsecase::new(sessions, terminal.clone());
    // When
    assert_eq!(
        usecase
            .dispatch_continuation(&continuation(
                "agent",
                delegate_origin("node", "initial"),
                "first\nsecond \r\n\r"
            ))
            .await
            .unwrap(),
        AgentSessionInitialInstructionDeliveryOutcome::Delivered
    );
    // Then
    let writes = terminal.writes.lock().unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].1, "first\nsecond \r\n\r");
}
