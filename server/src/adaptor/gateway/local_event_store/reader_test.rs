use super::*;
use crate::adaptor::presenter::connect::ConnectFailure;
use connectrpc::ErrorCode;

#[test]
fn test_sqlite読取_障害の分類を両repositoryまで保持する() {
    use crate::domain::agent_session::repository::AgentSessionRepositoryError;
    use crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError;
    // Given
    for (code, expected) in [
        (rusqlite::ffi::SQLITE_BUSY, ErrorCode::Unavailable),
        (rusqlite::ffi::SQLITE_LOCKED, ErrorCode::Unavailable),
        (rusqlite::ffi::SQLITE_CORRUPT, ErrorCode::DataLoss),
        (rusqlite::ffi::SQLITE_NOTADB, ErrorCode::DataLoss),
        (rusqlite::ffi::SQLITE_PERM, ErrorCode::FailedPrecondition),
        (
            rusqlite::ffi::SQLITE_READONLY,
            ErrorCode::FailedPrecondition,
        ),
        (
            rusqlite::ffi::SQLITE_CANTOPEN,
            ErrorCode::FailedPrecondition,
        ),
        (rusqlite::ffi::SQLITE_FULL, ErrorCode::FailedPrecondition),
        (rusqlite::ffi::SQLITE_IOERR, ErrorCode::FailedPrecondition),
        (rusqlite::ffi::SQLITE_NOMEM, ErrorCode::FailedPrecondition),
        (
            rusqlite::ffi::SQLITE_PROTOCOL,
            ErrorCode::FailedPrecondition,
        ),
        (rusqlite::ffi::SQLITE_TOOBIG, ErrorCode::FailedPrecondition),
        (rusqlite::ffi::SQLITE_NOLFS, ErrorCode::FailedPrecondition),
        (
            rusqlite::ffi::SQLITE_INTERRUPT,
            ErrorCode::FailedPrecondition,
        ),
        (rusqlite::ffi::SQLITE_AUTH, ErrorCode::FailedPrecondition),
        (rusqlite::ffi::SQLITE_ERROR, ErrorCode::Internal),
    ] {
        let sqlite = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        // When
        let error = storage_unavailable(&sqlite);
        // Then
        if expected == ErrorCode::FailedPrecondition {
            assert_eq!(crate::adaptor::gateway::shared::sqlite_failure::condition(&sqlite),
            crate::adaptor::gateway::shared::sqlite_failure::SqliteFailureCondition::Inaccessible);
        }
        assert_eq!(error.connect_code(), expected);
        assert_eq!(
            AgentSessionRepositoryError::from(error.clone()).connect_code(),
            expected
        );
        assert_eq!(
            ProviderLifecycleRepositoryError::from(error).connect_code(),
            expected
        );
    }
}

mod restored_memory_tests {
    use super::super::*;

    #[tokio::test]
    pub async fn test_読み込み待ち_実行前の期限切れでqueryを実行しない() {
        use crate::common::operation_context::Deadline;
        let pool = ReaderPool::new();
        let context =
            OperationContext::default().with_deadline(Deadline::new(std::time::Instant::now()));
        let result = crate::common::operation_context::scope(
            context,
            pool.submit(|_| -> Result<(), LocalEventQueryError> { panic!("expired query ran") }),
        )
        .await;
        assert_eq!(
            result,
            Err(LocalEventQueryError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "deadline exceeded".into()
                }
            ))
        );
    }
}
