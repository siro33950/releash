use super::*;

#[test]
fn test_workflow停止_分類とメッセージを保持する() {
    use crate::domain::failure::TechnicalFailure;
    // Given
    for stopped in [
        TechnicalFailure {
            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
            message: "Operation deadline exceeded".into(),
        },
        TechnicalFailure {
            nature: crate::domain::failure::TechnicalFailureNature::Cancelled,
            message: "Operation cancelled".into(),
        },
    ] {
        // When
        let error = WorkflowError::from(stopped.clone());
        // Then
        assert_eq!(
            error,
            WorkflowError::Technical(WorkflowTechnicalFailure::Failure(stopped.clone()))
        );
        assert_eq!(error.to_string(), stopped.to_string());
    }
}
pub(crate) mod workflow_error_tests {
    use super::super::*;

    #[test]
    fn test_workflow_error_display_keeps_legacy_prefixes() {
        assert_eq!(
            WorkflowError::validation("bad input").to_string(),
            "validation_error: bad input"
        );
        assert_eq!(
            WorkflowError::invalid_state("not waiting").to_string(),
            "invalid_state: not waiting"
        );
    }
}

#[test]
fn test_診断失敗_複数のcodeとmessageを従来の形式で表示する() {
    use crate::domain::workflow::value_objects::diagnostic::DiagnosticItem;
    // Given
    let items = [("WFS001", "invalid"), ("WFR001", "missing")]
        .into_iter()
        .map(|(code, message)| {
            DiagnosticItem::new(
                if code == "WFS001" {
                    crate::domain::workflow::DiagnosticKind::Syntax
                } else {
                    crate::domain::workflow::DefinitionErrorKind::UnresolvedReference.into()
                },
                message,
            )
        })
        .collect();
    // When / Then
    assert_eq!(
        WorkflowError::Diagnostics(items).to_string(),
        "workflow_diagnostics: WFS001: invalid; WFR001: missing"
    );
}

#[test]
fn test_版競合_業務上の競合だけを返す() {
    // Given
    let conflict = WorkflowError::Conflict("head advanced".into());
    let storage = crate::domain::local_event::CommitBatchError::AppendOutcomeUnknown.into();
    // When / Then
    assert!(conflict.is_version_conflict());
    assert!(!WorkflowError::is_version_conflict(&storage));
}

#[test]
fn test_node事実追記_分類と失敗理由と実行木の失敗種別を保持する() {
    // Given
    for failure in [
        crate::domain::local_event::CommitBatchError::QueueBusy.into(),
        crate::domain::local_event::CommitBatchError::Corrupt {
            correlation_id: "id".into(),
        }
        .into(),
        crate::domain::failure::TechnicalFailure {
            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
            message: "timeout".into(),
        }
        .into(),
        crate::domain::local_event::CommitBatchError::AppendOutcomeUnknown.into(),
    ] {
        let failure: crate::domain::failure::StorageFailure = failure;
        let expected = failure.with_message("append failed");
        let error = WorkflowError::Technical(expected.clone().into());
        // Then
        assert!(
            matches!(&error, WorkflowError::Technical(WorkflowTechnicalFailure::Store(actual)) if *actual == expected)
        );
        assert_eq!(error.to_string(), "append failed");
        assert_eq!(
            crate::domain::workflow::NodeExecutionFailureKind::of_runtime_failure(&error),
            crate::domain::workflow::NodeExecutionFailureKind::InfrastructureCrash
        );
    }
}

mod runtime_failure_classification {
    use super::*;
    use crate::domain::workflow::NodeExecutionFailureKind;

    #[test]
    fn workflow_failure_kind_only_uses_crash_for_storage_or_process_loss() {
        let validation_errors = [
            WorkflowError::Validation("missing prompt".to_string()),
            WorkflowError::Validation("bad output".to_string()),
            WorkflowError::InvalidState("not accepting output".to_string()),
            WorkflowError::UnauthorizedApprovalTarget("wrong execution".to_string()),
        ];
        for error in validation_errors {
            assert_eq!(
                crate::domain::workflow::NodeExecutionFailureKind::of_runtime_failure(&error),
                NodeExecutionFailureKind::ValidationFailure,
                "unexpected failure kind for {error:?}"
            );
        }

        assert_eq!(
            NodeExecutionFailureKind::of_runtime_failure(&WorkflowError::technical("io")),
            NodeExecutionFailureKind::InfrastructureCrash
        );
        assert_eq!(
            NodeExecutionFailureKind::of_runtime_failure(&WorkflowError::AgentSessionRejected(
                "admission rejected".into()
            )),
            NodeExecutionFailureKind::ValidationFailure
        );
    }
}
