use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::{
    definition_fixture::{command, workflow},
    execution_from_definition,
};

#[test]
fn test_commandの実行結果_再起動前の試行を受け付けない() {
    // Given
    let mut tree = execution_from_definition(workflow("wf", vec![command("main", "true")]));

    let id = NodeExecutionId::new("command-1".into()).unwrap();
    tree.start_root(
        &mut || id.clone(),
        &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id,
        1.0,
    )
    .unwrap();
    let attempt = CommandAttempt {
        execution_id: tree.id.clone(),
        node_execution_id: id.clone(),
        node_name: "main".into(),
        attempt: 1,
        worktree_path: "/repo".into(),
        contract: None,
    };
    assert!(command_attempt_is_current(&tree, &attempt));
    // When
    tree.restart_attempt(
        &id,
        crate::domain::workflow::entities::workflow_execution::AttemptRestartGrounds::UserRetry {
            presence: crate::domain::workflow::NodeProcessPresence::ConfirmedAbsent,
            worktree_exists: true,
        },
        NodeExecutionId::new("command-2".into()).unwrap(),
        2.0,
    )
    .unwrap();
    // Then
    assert!(!command_attempt_is_current(&tree, &attempt));
}

use crate::domain::daemon::{DaemonRepository, StopAcceptance, StopRequest};
use crate::test_support::daemon::serving;
#[tokio::test(start_paused = true)]
async fn test_daemon保存_進行中commandを待たず停止を受理し後始末で待つ() {
    // Given
    let repository = serving();
    let mut runtime =
        crate::usecase::workflow::runtime_command::runtime_command_tests::tests::test_runtime();
    runtime.progress.daemon = repository.clone();
    let admission = runtime.progress.command_admission().await;
    let usecase = crate::usecase::daemon::DaemonUsecase::new(repository.clone());
    // When
    let accepted = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        usecase.stop(StopRequest::Exit { code: 23 }),
    )
    .await
    .expect("timed out waiting for usecase.stop(StopRequest::Exit { code: 23 })");
    let mut drain = Box::pin(runtime.shutdown_active_commands());
    // Then
    assert_eq!(accepted, StopAcceptance::Started { code: 23 });
    assert!(!admission.admits().await);
    assert!(futures_util::poll!(drain.as_mut()).is_pending());
    assert_eq!(
        usecase.stop(StopRequest::Exit { code: 99 }).await,
        StopAcceptance::AlreadyAccepted
    );
    drop(admission);
    drain.await;
}

#[tokio::test(start_paused = true)]
async fn test_daemon停止完了_停止後の受付ガードが残っても期限後の遷移を妨げない() {
    // Given
    let repository = serving();
    repository.stop(StopRequest::Exit { code: 23 }).await;
    let mut runtime =
        crate::usecase::workflow::runtime_command::runtime_command_tests::tests::test_runtime();
    runtime.progress.daemon = repository.clone();
    let admission = runtime.progress.command_admission().await;
    // When
    let repeated = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        repository.stop(StopRequest::Exit { code: 99 }),
    )
    .await
    .expect("timed out waiting for repository.stop(StopRequest::Exit { code: 99 })");
    assert_eq!(repeated, StopAcceptance::AlreadyAccepted);
    tokio::time::timeout(std::time::Duration::from_secs(1), repository.stopped())
        .await
        .expect("timed out waiting for repository.stopped()");
    // Then
    assert_eq!(
        repository.info().await.serving_status,
        crate::domain::daemon::ServingStatus::Stopped
    );
    assert!(!admission.admits().await);
}
