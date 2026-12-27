use super::*;
use crate::domain::agent_session::ProviderAgentTerminalGatewayError;

#[test]
fn test_session起動停止_分類をruntimeまで保持する() {
    use crate::common::operation_context::OperationStopped;
    // Given
    use crate::domain::failure::TechnicalFailureNature;
    for (stopped, expected) in [
        (OperationStopped::Expired, TechnicalFailureNature::TimedOut),
        (
            OperationStopped::Cancelled,
            TechnicalFailureNature::Cancelled,
        ),
    ] {
        // When
        let error = activation_error(
            "session",
            AgentSessionLaunchUsecaseError::Technical(stopped.into()),
        );
        // Then
        assert!(
            matches!(error, WorkflowError::Technical(WorkflowTechnicalFailure::Failure(actual)) if actual.nature == expected)
        );
    }
}

#[test]
fn test_session依存先の技術的失敗_性質とメッセージをruntimeまで保持する() {
    use crate::domain::agent_session::{
        ProviderAgentLaunchGatewayError, ProviderAgentTerminalGatewayError,
    };
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    use crate::usecase::agent_session::AgentSessionLifecycleUsecaseError;
    // Given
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
        let launch = ProviderAgentLaunchGatewayError::Technical(failure.clone());
        let terminal = ProviderAgentTerminalGatewayError::Technical(failure.clone());
        // When
        let errors = [
            launch_failure(
                "launch Workflow AgentSession for NodeExecution 'node-1'".into(),
                AgentSessionLaunchUsecaseError::Launch(launch.clone()),
            ),
            launch_failure(
                "launch Workflow AgentSession for NodeExecution 'node-1'".into(),
                AgentSessionLaunchUsecaseError::Terminal(terminal.clone()),
            ),
            lifecycle_error(
                "launch Workflow AgentSession for NodeExecution 'node-1'".into(),
                AgentSessionLifecycleUsecaseError::Launch(launch),
            ),
            lifecycle_error(
                "launch Workflow AgentSession for NodeExecution 'node-1'".into(),
                AgentSessionLifecycleUsecaseError::Terminal(terminal),
            ),
        ];
        // Then
        for error in errors {
            assert!(
                matches!(error, WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Failure(actual)) if actual.nature == failure.nature && actual.message == format!("launch Workflow AgentSession for NodeExecution 'node-1': {}", failure.message) && actual.message.ends_with(&failure.message))
            );
        }
    }
}

#[test]
fn test_workflow_agent_session_activation_端末と起動の技術的失敗にsessionの文脈を添える() {
    // Given
    use crate::domain::agent_session::ProviderAgentLaunchGatewayError;
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    for (input, expected) in [
        (
            AgentSessionLaunchUsecaseError::Terminal(ProviderAgentTerminalGatewayError::Technical(
                TechnicalFailure {
                    nature: TechnicalFailureNature::Other,
                    message: "openpty failed".into(),
                },
            )),
            "activate Workflow AgentSession 'agent-session-1': openpty failed",
        ),
        (
            AgentSessionLaunchUsecaseError::Launch(ProviderAgentLaunchGatewayError::Technical(
                TechnicalFailure {
                    nature: TechnicalFailureNature::Transient,
                    message: "unavailable".into(),
                },
            )),
            "activate Workflow AgentSession 'agent-session-1': unavailable",
        ),
    ] {
        // When
        let error = activation_error("agent-session-1", input);
        // Then
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn test_workflow_agent_session_activation_owner競合の文言を保持する() {
    // Given
    let failure =
        AgentSessionLaunchUsecaseError::Terminal(ProviderAgentTerminalGatewayError::OwnerConflict);
    // When
    let error = activation_error("agent-session-1", failure);
    // Then
    assert!(
        matches!(error, WorkflowError::AgentSessionRejected(ref message) if message == "activate Workflow AgentSession 'agent-session-1': kind=owner_conflict")
    );
}

#[test]
fn test_session保存失敗_起動とライフサイクルの入口が保存エラーの種類を保持する() {
    // Given
    let source = crate::domain::local_event::LocalEventQueryError::QueryBusy;
    let lifecycle = AgentSessionLifecycleUsecaseError::Store(source.clone().into());
    let launch = AgentSessionLaunchUsecaseError::Store(source.clone().into());
    // When
    let errors = [
        lifecycle_error("resume".into(), lifecycle),
        launch_failure("prepare".into(), launch),
    ];
    // Then
    for error in errors {
        assert!(
            matches!(error, WorkflowError::Technical(WorkflowTechnicalFailure::Store(failure)) if failure.source == crate::domain::failure::StorageFailureSource::Query(source.clone()))
        );
    }
}
