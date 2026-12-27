use super::*;

#[test]
fn test_workflow変換は記録先の版競合を保持する() {
    let conflict = WorkflowError::Conflict("head advanced".into());
    for source in [
        crate::domain::failure::StorageFailure::from(conflict),
        crate::domain::failure::StorageFailure::from(
            crate::domain::local_event::CommitBatchError::TreeHeadConflict,
        ),
    ] {
        let error = workflow_storage_error(source, "creation failed");
        assert!(error.is_version_conflict());
    }
}

#[test]
fn test_storeの版競合_workflowの競合に書込失敗の理由を保持する() {
    use crate::domain::local_event::StreamVersion;
    // Given
    for source in [
        CommitBatchError::TreeHeadConflict,
        CommitBatchError::StreamHeadConflict {
            current: StreamVersion::new(2).unwrap(),
        },
    ] {
        let expected = format!("node fact append failed: {source}");
        // When
        let error = WorkflowError::from(source);
        // Then
        assert_eq!(error, WorkflowError::Conflict(expected));
    }
}

#[test]
fn test_書込失敗_workflow変換後も分類を保持する() {
    // Given
    for error in [
        CommitBatchError::QueueBusy,
        CommitBatchError::CapacityExceeded,
        CommitBatchError::AppendOutcomeUnknown,
    ] {
        let expected = error.clone();
        // When / Then
        let actual = WorkflowError::from(error);
        assert!(
            matches!(actual, WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(failure)) if failure.source == StorageFailureSource::Commit(expected))
        );
    }
}

#[test]
fn test_storeの期限切れを各repositoryが混雑へ潰さない() {
    use crate::adaptor::presenter::connect::ConnectFailure;
    use crate::domain::agent_session::repository::AgentSessionRepositoryError;
    use crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError;
    use connectrpc::ErrorCode;
    // Given / When / Then
    assert_eq!(
        AgentSessionRepositoryError::from(LocalEventQueryError::Technical(
            crate::domain::failure::TechnicalFailure {
                nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                message: "deadline exceeded".into()
            }
        ))
        .connect_code(),
        ErrorCode::DeadlineExceeded
    );
    assert_eq!(
        ProviderLifecycleRepositoryError::from(LocalEventQueryError::Technical(
            crate::domain::failure::TechnicalFailure {
                nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                message: "deadline exceeded".into()
            }
        ))
        .connect_code(),
        ErrorCode::DeadlineExceeded
    );
}
