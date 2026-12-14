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
    fn test_session所有済みと保存競合を区別して伝播する() {
        use super::super::AgentSessionUsecaseError;

        // Given / When / Then
        for source in [
            AgentSessionUsecaseError::Conflict,
            AgentSessionUsecaseError::ProviderSessionAlreadyOwned {
                agent_session_id: "owner".into(),
            },
        ] {
            let expected = match &source {
            AgentSessionUsecaseError::Conflict => {
                crate::domain::agent_session::repository::AgentSessionRepositoryError::Conflict
                    .into()
            }
            AgentSessionUsecaseError::ProviderSessionAlreadyOwned { agent_session_id } => {
                crate::domain::agent_session::repository::AgentSessionRepositoryError::ProviderSessionAlreadyOwned {
                    agent_session_id: agent_session_id.clone(),
                }
                .into()
            }
            _ => unreachable!(),
        };
            assert_eq!(
                super::super::map_session_error(source),
                super::super::AgentSessionLifecycleUsecaseError::Conflict(expected)
            );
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

    #[test]
    fn test_session失敗_全変種から技術的な失敗だけを参照する() {
        use super::super::AgentSessionLifecycleUsecaseError as E;
        use crate::domain::agent_session::{
            ProviderAgentLaunchGatewayError as L, ProviderAgentTerminalGatewayError as T,
        };
        use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
        // Given
        let storage = crate::domain::failure::StorageFailure::from(
            crate::domain::local_event::CommitBatchError::QueueBusy,
        );
        // When / Then
        for error in [
            E::NotFound,
            E::InvalidOperation,
            E::ProviderUnavailable,
            E::StorageUnavailable,
            E::Corrupt,
            E::Store(storage.clone()),
            E::Conflict(storage.clone()),
            E::Launch(L::InvalidInput),
            E::Terminal(T::NotFound("missing".into())),
            E::Terminal(T::InvalidOperation("invalid".into())),
            E::Terminal(T::StaleAttachment),
            E::Terminal(T::OwnerConflict),
            E::Workflow(crate::domain::workflow::WorkflowError::NotFound(
                "missing".into(),
            )),
        ] {
            assert_eq!(error.technical_failure(), None);
        }
        for nature in [
            TechnicalFailureNature::Transient,
            TechnicalFailureNature::TimedOut,
            TechnicalFailureNature::Cancelled,
            TechnicalFailureNature::Other,
        ] {
            let failure = TechnicalFailure {
                nature,
                message: "source failure".into(),
            };
            for error in [
                E::Launch(L::Technical(failure.clone())),
                E::Terminal(T::Technical(failure.clone())),
                E::Workflow(failure.clone().into()),
            ] {
                assert_eq!(error.technical_failure(), Some(&failure));
            }
        }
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
