#[test]
fn test_workflow起動_停止分類をgateway境界で保持する() {
    use crate::adaptor::presenter::connect::ConnectFailure;
    use crate::common::operation_context::OperationStopped;
    // Given
    for stopped in [OperationStopped::Expired, OperationStopped::Cancelled] {
        // When
        let error = crate::domain::workflow::WorkflowError::from(stopped);
        // Then
        assert_eq!(
            error.connect_code(),
            crate::domain::failure::TechnicalFailure::from(stopped).connect_code()
        );
    }
}
pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn test_node事実追記_runtimeからconnectまで分類を保持する() {
        use crate::adaptor::presenter::connect::ConnectFailure;
        // Given
        for (failure, code) in [
            (
                crate::domain::local_event::CommitBatchError::QueueBusy.into(),
                connectrpc::ErrorCode::Unavailable,
            ),
            (
                crate::domain::local_event::CommitBatchError::Corrupt {
                    correlation_id: "id".into(),
                }
                .into(),
                connectrpc::ErrorCode::DataLoss,
            ),
            (
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "timeout".into(),
                }
                .into(),
                connectrpc::ErrorCode::DeadlineExceeded,
            ),
            (
                crate::domain::local_event::CommitBatchError::AppendOutcomeUnknown.into(),
                connectrpc::ErrorCode::Aborted,
            ),
        ] {
            let failure: crate::domain::failure::StorageFailure = failure;
            let error = workflow_storage_error(failure, "node append failed");
            // Then
            assert_eq!(error.connect_code(), code);
            assert_eq!(
                crate::adaptor::presenter::connect::classified_error(error).code,
                code
            );
        }
    }
}
