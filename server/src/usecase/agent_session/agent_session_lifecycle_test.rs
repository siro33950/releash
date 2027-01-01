mod error_tests {
    use super::super::*;

    use crate::domain::workflow::WorkflowError;

    #[test]
    fn test_session操作を経由してもworkflowの失敗分類と保存結果不明を保持する() {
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
            WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                crate::domain::local_event::CommitBatchError::AppendOutcomeUnknown.into(),
            )),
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

#[tokio::test]
async fn test_異常終了_終了を保存できたときだけ実行木に再起動を一度頼む() {
    // Given
    let fixture = before_conversation();
    let observe = || {
        fixture
            .lifecycle
            .observe_process_exit("agent", 1, Some(1), "exit")
    };
    // When
    let failed = observe().await;
    let requests_after_failure = fixture.trees.restart_requests.lock().unwrap().len();
    fixture
        .repository
        .save_success
        .store(true, std::sync::atomic::Ordering::SeqCst);
    observe().await.unwrap();
    observe().await.unwrap();
    // Then
    assert!(failed.is_err());
    assert_eq!(requests_after_failure, 0);
    assert_eq!(
        *fixture.trees.restart_requests.lock().unwrap(),
        [("tree".to_owned(), "agent".to_owned())]
    );
}

fn before_conversation() -> crate::usecase::agent_session::test_helpers::ResumeFixture {
    use crate::domain::agent_session::{
        aggregates::AgentSession, repository::VersionedAgentSession,
        test_helpers::workflow_location,
    };
    use crate::domain::provider_lifecycle::ProviderKind;
    use crate::domain::workspace_tree::WorkspaceIdentity;
    use crate::usecase::agent_session::{test_helpers::resume_fixture, SessionResumeOutcome};
    let fixture = resume_fixture(SessionResumeOutcome::ConversationResumed);
    let mut session = AgentSession::create(
        "agent",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("tree", "node"),
    )
    .unwrap();
    session.take_uncommitted_events();
    *fixture.repository.stored.lock().unwrap() = Some(VersionedAgentSession::restored(session, 1));
    fixture
}

#[tokio::test]
async fn test_異常終了_再起動の依頼が失敗しても起動の紐付けを解放し後始末して失敗を返す() {
    use super::*;
    use crate::domain::provider_lifecycle::ProviderKind;
    use crate::domain::workflow::WorkflowError;
    // Given
    let fixture = before_conversation();
    fixture
        .repository
        .save_success
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let error = WorkflowError::technical("execution tree runtime unavailable");
    *fixture.trees.restart_error.lock().unwrap() = Some(error.clone());
    let scope = ProviderLifecycleScope::new("agent").unwrap();
    let provider = &fixture.lifecycle.lifecycle;
    provider
        .arm(
            ProviderLifecycleSlotId::new("slot").unwrap(),
            ProviderKind::Claude,
            scope.clone(),
        )
        .await
        .unwrap();
    // When
    let result = fixture
        .lifecycle
        .observe_process_exit("agent", 1, Some(1), "exit")
        .await;
    let active = provider
        .active_launch_id(ProviderKind::Claude, &scope)
        .await
        .unwrap();
    // Then
    assert_eq!(
        result,
        Err(AgentSessionLifecycleUsecaseError::Workflow(error))
    );
    assert_eq!(active, None);
    assert_eq!(*fixture.launches.cleanups.lock().unwrap(), ["agent"]);
}

#[tokio::test]
async fn test_プロセス終了_保存に成功した世代の端末通知だけを反映対象から外す() {
    use crate::domain::terminal_surface::TerminalProgramStatusesVersion;
    // Given
    let fixture = before_conversation();
    let sessions = &fixture.lifecycle.sessions;
    let exited = TerminalProgramStatusesVersion::new(7.into(), 1);
    let next = TerminalProgramStatusesVersion::new(8.into(), 1);
    // When
    let failed = fixture
        .lifecycle
        .observe_process_exit("agent", 7, Some(1), "failed")
        .await;
    // Then
    assert!(failed.is_err());
    assert!(sessions.awaits_program_statuses("agent", exited));
    // When
    fixture
        .repository
        .save_success
        .store(true, std::sync::atomic::Ordering::SeqCst);
    fixture
        .lifecycle
        .observe_process_exit("agent", 7, Some(1), "exit")
        .await
        .unwrap();
    // Then
    assert!(!sessions.awaits_program_statuses("agent", exited));
    assert!(sessions.awaits_program_statuses("agent", next));
}

#[tokio::test]
async fn test_終了後の再照合_終了直前に保存できなかった端末の記録で活動を上書きしない() {
    use crate::domain::agent_session::AgentSessionActivity;
    use crate::domain::terminal_surface::{
        entities::TerminalProgramStatuses, ProgramStatus, ProgramStatusRecordId,
        ProgramStatusReport,
    };
    use crate::usecase::agent_session::{
        test_helpers::resume_fixture, AgentSessionUsecaseError, SessionResumeOutcome,
    };
    use std::sync::atomic::Ordering;

    // Given
    let fixture = resume_fixture(SessionResumeOutcome::ConversationResumed);
    let sessions = &fixture.sessions;
    let session = sessions
        .program_status_session("agent", Some(7.into()))
        .await
        .unwrap()
        .unwrap();
    let mut statuses = TerminalProgramStatuses::new(7.into());
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Blocked,
    });
    let saves = &fixture.repository.save_success;
    {
        let _operation = sessions.lock_operation("agent").await.unwrap();
        saves.store(true, Ordering::SeqCst);
        sessions
            .observe_activity("agent", AgentSessionActivity::Working, "working")
            .await
            .unwrap();
        saves.store(false, Ordering::SeqCst);
        for request in ["status", "before-exit"] {
            let result = sessions
                .observe_program_statuses("agent", session.clone(), &statuses, request)
                .await;
            assert!(matches!(result, Err(AgentSessionUsecaseError::Unavailable)));
        }
    }
    assert!(sessions.awaits_program_statuses("agent", statuses.version()));
    saves.store(true, Ordering::SeqCst);

    // When
    fixture
        .lifecycle
        .observe_process_exit("agent", 7, Some(0), "exit")
        .await
        .unwrap();
    let _operation = sessions.lock_operation("agent").await.unwrap();
    let result = sessions
        .observe_program_statuses("agent", session, &statuses, "reconcile")
        .await
        .unwrap();

    // Then
    assert!(!sessions.awaits_program_statuses("agent", statuses.version()));
    assert!(result.is_none());
    let saved = fixture.repository.observations.lock().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].activity(), AgentSessionActivity::Working);
}
