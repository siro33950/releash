use super::*;
use crate::domain::agent_session::ProviderAgentTerminalGatewayError;

#[test]
fn test_session起動停止_分類をruntimeまで保持する() {
    use crate::common::operation_context::OperationStopped;
    // Given
    for stopped in [OperationStopped::Expired, OperationStopped::Cancelled] {
        // When
        let error = activation_error(
            "session",
            AgentSessionLaunchUsecaseError::Technical(stopped.into()),
        );
        // Then
        assert!(
            matches!(error, WorkflowError::Technical(WorkflowTechnicalFailure::Failure(actual)) if actual.nature == crate::domain::failure::TechnicalFailure::from(stopped).nature)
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
        let spawn = ProviderAgentTerminalGatewayError::Technical(failure.clone());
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
            launch_failure(
                "launch Workflow AgentSession for NodeExecution 'node-1'".into(),
                AgentSessionLaunchUsecaseError::Terminal(spawn.clone()),
            ),
            lifecycle_error(
                "launch Workflow AgentSession for NodeExecution 'node-1'".into(),
                AgentSessionLifecycleUsecaseError::Launch(launch),
            ),
            lifecycle_error(
                "launch Workflow AgentSession for NodeExecution 'node-1'".into(),
                AgentSessionLifecycleUsecaseError::Terminal(terminal),
            ),
            lifecycle_error(
                "launch Workflow AgentSession for NodeExecution 'node-1'".into(),
                AgentSessionLifecycleUsecaseError::Terminal(spawn),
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
fn test_workflow_agent_session_activation_terminal_spawn分類をcontext付きで保持する() {
    // Given
    let input = AgentSessionLaunchUsecaseError::Terminal(
        ProviderAgentTerminalGatewayError::Technical(crate::domain::failure::TechnicalFailure {
            nature: crate::domain::failure::TechnicalFailureNature::Other,
            message: "openpty failed".to_string(),
        }),
    );
    // When
    let error = activation_error("agent-session-1", input);
    // Then
    assert_eq!(
        error.to_string(),
        "activate Workflow AgentSession 'agent-session-1': openpty failed"
    );
}

#[test]
fn test_workflow_agent_session_activation_terminal以外の既存表現を維持する() {
    // Given
    let input = AgentSessionLaunchUsecaseError::Launch(
        crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(
            crate::domain::failure::TechnicalFailure {
                nature: crate::domain::failure::TechnicalFailureNature::Transient,
                message: "unavailable".into(),
            },
        ),
    );
    // When
    let error = activation_error("agent-session-1", input);
    // Then
    assert_eq!(
        error.to_string(),
        "activate Workflow AgentSession 'agent-session-1': unavailable"
    );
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
