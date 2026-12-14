#[test]
fn test_再開エラーの変換_所有済みと保存競合を区別して伝播する() {
    use crate::usecase::agent_session::AgentSessionUsecaseError;

    // Given
    use crate::domain::agent_session::repository::AgentSessionRepositoryError as RepositoryError;
    for (source, expected) in [
        (
            AgentSessionUsecaseError::Conflict,
            RepositoryError::Conflict,
        ),
        (
            AgentSessionUsecaseError::ProviderSessionAlreadyOwned {
                agent_session_id: "owner".into(),
            },
            RepositoryError::ProviderSessionAlreadyOwned {
                agent_session_id: "owner".into(),
            },
        ),
    ] {
        // When
        let actual = super::map_session_error(source);
        // Then
        assert_eq!(
            actual,
            super::AgentSessionLifecycleUsecaseError::Conflict(expected.into())
        );
    }
}

#[test]
fn test_session失敗_全変種から技術的な失敗だけを参照する() {
    use super::AgentSessionLifecycleUsecaseError as E;
    use crate::domain::agent_session::{
        ProviderAgentLaunchGatewayError as L, ProviderAgentTerminalGatewayError as T,
    };
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    // Given
    let storage = crate::domain::failure::StorageFailure::from(
        crate::domain::local_event::CommitBatchError::QueueBusy,
    );
    // When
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
        let actual = error.technical_failure();
        // Then
        assert_eq!(actual, None);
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
            // When
            let actual = error.technical_failure();
            // Then
            assert_eq!(actual, Some(&failure));
        }
    }
}
