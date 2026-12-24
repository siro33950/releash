use super::DeferredStartedExecutionTreeRegistrar;
use crate::domain::agent_session::aggregates::{AgentSession, AgentSessionProcessExitOutcome};
use crate::domain::agent_session::test_helpers::workflow_location;
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::WorkflowError;
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::agent_session::AgentSessionExecutionTreeLifecycle;

#[test]
fn test_異常終了後の再起動依頼_実行木の委譲先がなければ失敗を返す() {
    // Given
    let registrar = DeferredStartedExecutionTreeRegistrar::new();
    let mut session = AgentSession::create(
        "agent",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Codex,
        Default::default(),
        workflow_location("tree", "node"),
    )
    .unwrap();
    let AgentSessionProcessExitOutcome::AbnormallyExitedBeforeConversation(exit) =
        session.observe_provider_process_exit(Some(1))
    else {
        panic!("expected abnormal exit before conversation");
    };

    // When
    let result = registrar.schedule_restart_after_abnormal_exit("tree", exit);

    // Then
    assert_eq!(
        result,
        Err(WorkflowError::technical(
            "execution tree runtime unavailable"
        ))
    );
}
