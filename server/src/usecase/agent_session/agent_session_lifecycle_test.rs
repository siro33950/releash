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
    use crate::domain::agent_session::aggregates::AgentSessionOpenFailure;
    use crate::domain::workflow::WorkflowError;
    use crate::usecase::agent_session::test_helpers::*;
    use crate::usecase::agent_session::SessionResumeOutcome;
    for (result, expected) in [
        (
            SessionResumeOutcome::ConversationResumed,
            Ok(AgentSessionOpenOutcome::Resumed),
        ),
        (
            SessionResumeOutcome::AttemptRestarted {
                restarted: crate::domain::workflow::NodeExecutionId::new("next".into()).unwrap(),
            },
            Ok(AgentSessionOpenOutcome::Restarted),
        ),
        (
            SessionResumeOutcome::AttemptNotStarted {
                failure: WorkflowError::RestartedAttemptNotStarted("spawn".into()),
            },
            Err(AgentSessionOpenFailure::SuccessorNotStarted(Some(
                AgentSessionLifecycleUsecaseError::Workflow(
                    WorkflowError::RestartedAttemptNotStarted("spawn".into()),
                ),
            ))),
        ),
    ] {
        // Given
        let ResumeFixture {
            lifecycle,
            trees,
            launches,
            terminal,
            ..
        } = resume_fixture(result);
        // When
        let outcome = lifecycle.open("agent", "open").await;

        // Then
        assert_eq!(outcome, expected);
        assert_eq!(
            trees.resume_requests.lock().unwrap().as_slice(),
            &[("tree".to_owned(), "agent".to_owned())]
        );
        assert!(launches.launches.lock().unwrap().is_empty());
        assert_eq!(terminal.spawns.load(std::sync::atomic::Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn test_sessionを開く_存在しなければ再開も起動もせず不在を返す() {
    use super::*;
    use crate::usecase::agent_session::{test_helpers::resume_fixture, SessionResumeOutcome};
    // Given
    let fixture = resume_fixture(SessionResumeOutcome::ConversationResumed);
    *fixture.repository.stored.lock().unwrap() = None;
    // When
    let result = fixture.lifecycle.open("agent", "open").await;
    // Then
    assert_eq!(result, Ok(AgentSessionOpenOutcome::Absent));
    assert!(fixture.trees.resume_requests.lock().unwrap().is_empty());
    assert!(fixture.launches.launches.lock().unwrap().is_empty());
    assert_eq!(
        fixture
            .terminal
            .spawns
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}
