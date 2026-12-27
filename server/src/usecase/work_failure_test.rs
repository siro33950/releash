use super::*;
use crate::common::retry::AttemptProgress;
use crate::domain::failure::{StorageFailure, TechnicalFailure};
use crate::domain::local_event::{CommitBatchError, LocalEventQueryError, StreamVersion};
use crate::domain::workflow::WorkflowError;
use crate::usecase::failure::next_attempt;

#[test]
fn test_作業列の失敗_版競合だけが業務の手順を読み直す() {
    for source in [
        CommitBatchError::TreeHeadConflict,
        CommitBatchError::StreamHeadConflict {
            current: StreamVersion::new(2).unwrap(),
        },
    ] {
        let error = WorkflowError::from(source);
        assert_eq!(
            Failure::from(&error),
            Failure::Business(BusinessFailure::VersionConflict)
        );
        assert_eq!(
            next_attempt(Failure::from(&error)),
            Some(AttemptProgress::Reload)
        );
    }
    for source in [
        CommitBatchError::PayloadConflict,
        CommitBatchError::CapacityExceeded,
    ] {
        let error = WorkflowError::from(source);
        assert_eq!(
            Failure::from(&error),
            Failure::Technical(TechnicalFailureNature::Other)
        );
        assert_eq!(next_attempt(Failure::from(&error)), None);
    }
    let error = WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
        StorageFailure::from(LocalEventQueryError::CanonicalWriterRequired),
    ));
    assert_eq!(next_attempt(Failure::from(&error)), None);
    let stored_conflict =
        WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
            StorageFailure::from(WorkflowError::Conflict("head advanced".into())),
        ));
    assert_eq!(
        Failure::from(&stored_conflict),
        Failure::Business(BusinessFailure::VersionConflict)
    );
    assert_eq!(
        next_attempt(Failure::from(&stored_conflict)),
        Some(AttemptProgress::Reload)
    );
    let stored_commit_conflict =
        WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
            StorageFailure::from(CommitBatchError::TreeHeadConflict),
        ));
    assert_eq!(
        Failure::from(&stored_commit_conflict),
        Failure::Business(BusinessFailure::VersionConflict)
    );
}

#[test]
fn test_作業列の失敗_技術的な性質を保ち一時的な失敗だけ続行する() {
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let error =
            WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                TechnicalFailure {
                    nature,
                    message: "operation failed".into(),
                }
                .into(),
            ));
        let failure = Failure::from(&error);
        assert_eq!(failure, Failure::Technical(nature));
        assert_eq!(
            next_attempt(failure),
            if nature == TechnicalFailureNature::Transient {
                Some(AttemptProgress::Continue)
            } else {
                None
            }
        );
    }
}

#[test]
fn test_結果不明の追記_技術的な再確認を続け元の失敗を保持する() {
    let error = WorkflowError::from(CommitBatchError::AppendOutcomeUnknown);
    assert_eq!(
        Failure::from(&error),
        Failure::Technical(TechnicalFailureNature::Transient)
    );
    assert_eq!(
        next_attempt(Failure::from(&error)),
        Some(AttemptProgress::Continue)
    );
    assert!(matches!(
        error,
        WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
            crate::domain::failure::StorageFailure {
                source: crate::domain::failure::StorageFailureSource::Commit(
                    CommitBatchError::AppendOutcomeUnknown
                ),
                ..
            }
        ))
    ));
}

#[test]
fn test_技術的な失敗の包み_全ての性質を同じ値で保持する() {
    use crate::domain::local_event::{SafeOperationFailure, SessionOperationFailureKind};
    // Given / When / Then
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let technical = TechnicalFailure {
            nature,
            message: "failed".into(),
        };
        let safe = SafeOperationFailure::new(
            SessionOperationFailureKind::PersistFailure,
            nature,
            "failed",
            "id",
        );
        assert_eq!(Failure::from(&technical), Failure::Technical(nature));
        assert_eq!(Failure::from(&safe), Failure::Technical(nature));
    }
}

#[test]
fn test_監視失敗_リポジトリ未提供は業務失敗として入口の分類と一致する() {
    use crate::usecase::state_subscription::StateReadError;
    use crate::usecase::watcher::UsecaseError;
    // Given
    let error = UsecaseError::RepositoryUnavailable;
    let expected = Failure::Business(BusinessFailure::Other);
    // When / Then
    assert_eq!(Failure::from(&error), expected);
    let read = StateReadError::from_error(error);
    assert_eq!(Failure::from(&read), expected);
}

#[test]
fn test_読み取り失敗_中の技術的性質とnotion通信失敗の分類を保つ() {
    use crate::usecase::state_subscription::StateReadError;
    // Given / When / Then
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let read = StateReadError::from_error(TechnicalFailure {
            nature,
            message: "read failed".into(),
        });
        assert_eq!(Failure::from(&read), Failure::Technical(nature));
    }
    let error = crate::domain::notion::NotionError::RequestFailed("request failed".into());
    assert_eq!(
        Failure::from(&error),
        Failure::Technical(TechnicalFailureNature::Transient)
    );
}

#[test]
fn test_ui状態の失敗_版競合を業務失敗として保持する() {
    assert_eq!(
        Failure::from(&crate::domain::workspace_state::WorkspaceStateError::VersionConflict),
        Failure::Business(BusinessFailure::VersionConflict)
    );
}

#[test]
fn test_ui状態の技術的失敗_停止の種別を保持する() {
    for nature in [
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
    ] {
        // Given
        let error =
            crate::domain::workspace_state::WorkspaceStateError::Technical(TechnicalFailure {
                nature,
                message: "stopped".into(),
            });
        // When / Then
        assert_eq!(Failure::from(&error), Failure::Technical(nature));
    }
}

#[test]
fn test_workflow診断失敗_業務失敗に分類する() {
    // Given / When / Then
    assert_eq!(
        Failure::from(&WorkflowError::Diagnostics(Vec::new())),
        Failure::Business(BusinessFailure::Other)
    );
}

#[test]
fn test_会話の保存失敗_競合は読み直し一時停止は続行し破損時は再試行しない() {
    use crate::domain::agent_session::repository::AgentSessionRepositoryError as Error;
    // Given
    for (error, expected) in [
        (Error::Conflict, Some(AttemptProgress::Reload)),
        (Error::Unavailable, Some(AttemptProgress::Continue)),
        (Error::Corrupt, None),
        (Error::InvalidRequest, None),
    ] {
        // When
        let attempt = next_attempt(Failure::from(&error));
        // Then
        assert_eq!(attempt, expected, "{error:?}");
    }
}

#[test]
fn test_provider_title失敗_元の性質だけで再試行を決める() {
    use crate::domain::agent_session::ProviderSessionTitleGatewayError;
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        // Given
        let error = ProviderSessionTitleGatewayError::Technical(TechnicalFailure {
            nature,
            message: "read failure".into(),
        });
        // When
        let failure = Failure::from(&error);
        // Then
        assert_eq!(failure, Failure::Technical(nature));
        assert_eq!(
            next_attempt(failure).is_some(),
            nature == TechnicalFailureNature::Transient
        );
    }
}
