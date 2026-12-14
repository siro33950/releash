mod error_tests {
    use super::super::*;

    use crate::domain::workflow::WorkflowError;

    #[test]
    fn test_session操作を経由してもworkflowの失敗分類を保持する() {
        // Given / When / Then
        for error in [
            WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                crate::domain::failure::StorageFailure::from(
                    crate::domain::local_event::CommitBatchError::QueueBusy,
                )
                .with_message("busy"),
            )),
            WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                crate::domain::failure::StorageFailure::from(
                    crate::domain::local_event::CommitBatchError::PayloadConflict,
                )
                .with_message("repair"),
            )),
            WorkflowError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Cancelled,
                    message: "query cancelled".into(),
                }
                .into(),
            ),
            WorkflowError::technical("internal"),
            WorkflowError::IncompatibleStoredEvent("version".into()),
            WorkflowError::CorruptStoredState("corrupt".into()),
            WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                (crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "failure".into(),
                })
                .into(),
            )),
            WorkflowError::Conflict("revision".into()),
        ] {
            let expected = match &error {
                WorkflowError::Technical(
                    crate::domain::workflow::WorkflowTechnicalFailure::Store(failure),
                ) => AgentSessionLifecycleUsecaseError::Store(failure.clone()),
                WorkflowError::CorruptStoredState(_) => AgentSessionLifecycleUsecaseError::Corrupt,
                WorkflowError::Conflict(_) => {
                    AgentSessionLifecycleUsecaseError::Conflict(error.clone().into())
                }
                _ => AgentSessionLifecycleUsecaseError::Workflow(error.clone()),
            };
            assert_eq!(map_workflow_error(error), expected);
        }
    }

    #[test]
    fn test_workflowの結果不明を一時的なstore失敗に変えない() {
        let error =
            WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                crate::domain::local_event::CommitBatchError::AppendOutcomeUnknown.into(),
            ));
        // When / Then
        assert_eq!(
            map_workflow_error(error),
            AgentSessionLifecycleUsecaseError::Store(
                crate::domain::local_event::CommitBatchError::AppendOutcomeUnknown.into()
            )
        );
    }
}

#[tokio::test]
async fn test_sessionを開く_実行木が再開を担うときはproviderを直接起動しない() {
    use super::*;
    use crate::domain::agent_session::aggregates::AgentSession;
    use crate::domain::agent_session::services::AgentSessionService;
    use crate::domain::agent_session::test_helpers::workflow_location;
    use crate::domain::provider_lifecycle::ProviderKind;
    use crate::domain::workflow::entities::workflow_execution::SessionResumeOwner;
    use crate::domain::workflow::NodeExecutionId;
    use crate::domain::workspace_tree::WorkspaceIdentity;
    use crate::usecase::agent_session::test_helpers::*;
    use crate::usecase::test_helpers::{TestCredentials, TestIdentity};

    // Given
    let mut session = AgentSession::create(
        "agent",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("tree", "node"),
    )
    .unwrap();
    session
        .associate_provider_session("conversation", None)
        .unwrap();
    let terminal = Arc::new(BlockingLaunchTerminal {
        presence: std::sync::Mutex::new(ManagedPtyPresence::ConfirmedAbsent),
        spawn_entered: Default::default(),
        spawn_release: Default::default(),
        spawns: Default::default(),
        deletes: Default::default(),
    });
    let sessions = Arc::new(AgentSessionUsecase::new(
        Arc::new(FailingSaveRepository::new(session)),
        Arc::new(FakeThreadRepository::default()),
        AgentSessionService::new(
            terminal.clone(),
            Arc::new(RecordingTerminalInput::default()),
        ),
        crate::usecase::workspace_state::test_support::test_session_tabs(),
    ));
    let trees = Arc::new(RecordingStartedExecutionTrees {
        resume_owner: Some(SessionResumeOwner::ExecutionTree(
            NodeExecutionId::new("node".into()).unwrap(),
        )),
        ..Default::default()
    });
    let launches = Arc::new(RecordingLaunchGateway::default());
    let lifecycle = AgentSessionLifecycleUsecase::new(
        Arc::new(TestIdentity),
        sessions,
        Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(TestCredentials),
            Arc::new(RecordingLifecycleEvents::default()),
        )),
        provider_runtime(
            Arc::new(FixedAvailability {
                available: true,
                checks: Default::default(),
            }),
            launches.clone(),
            terminal.clone(),
        ),
        hook_health_usecase(),
        crate::test_support::state_subscription::test_subscriptions(),
        trees.clone(),
        crate::usecase::workspace_tree::test_support::TestWorkspaceTreeRepository::new(),
        Arc::new(crate::usecase::workflow::test_helpers::TestWorkflowServices),
    );

    // When
    let outcome = lifecycle.open("agent", "open").await.unwrap();

    // Then
    assert_eq!(outcome, AgentSessionOpenOutcome::Resumed);
    assert_eq!(
        trees.resume_requests.lock().unwrap().as_slice(),
        &[("tree".to_owned(), "agent".to_owned())]
    );
    assert!(launches.launches.lock().unwrap().is_empty());
    assert_eq!(terminal.spawns.load(std::sync::atomic::Ordering::SeqCst), 0);
}
