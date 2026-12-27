use super::*;
use crate::domain::agent_session::aggregates::AgentSessionOpenFailure;
use crate::domain::workflow::WorkflowError;
use crate::test_support::state_subscription::test_subscriptions;
use crate::usecase::agent_session::test_helpers::failed_opening;

#[tokio::test]
async fn test_sessionを開く_登録前に取り消すと未開始に戻して通知する() {
    // Given
    let subscriptions = test_subscriptions();
    let mut changes = subscriptions.changes();
    let openings = failed_opening(subscriptions);
    let trial = openings.begin("agent").unwrap();
    // When
    drop(trial);
    // Then
    assert!(
        matches!(changes.try_recv(), Ok(StateChangeSource::SessionOpening(id)) if id == "agent")
    );
    assert_eq!(
        openings.access("agent", AgentSessionAvailability::Paused),
        AgentSessionAccess::Unopened
    );
}

#[tokio::test(start_paused = true)]
async fn test_sessionを開く_登録中は重複を防ぎ配信開始後に後継の起動失敗を記録する() {
    // Given
    let subscriptions = test_subscriptions();
    let mut changes = subscriptions.changes();
    let openings = failed_opening(subscriptions);
    // When
    let registered = openings.begin("agent").unwrap().registered();
    let duplicate = openings.begin("agent");
    let notification = changes.try_recv();
    // Then
    assert!(duplicate.is_none());
    assert!(matches!(
        notification,
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    // When
    drop(registered);
    let change = tokio::time::timeout(std::time::Duration::from_secs(2), changes.recv())
        .await
        .expect("登録解除後のSessionOpening通知を待機中、変更通知なし")
        .unwrap();
    // Then
    assert!(matches!(change, StateChangeSource::SessionOpening(id) if id == "agent"));
    assert_eq!(
        openings.access("agent", AgentSessionAvailability::Paused),
        AgentSessionAccess::Failed(AgentSessionOpenFailure::SuccessorNotStarted(Some(
            AgentSessionLifecycleUsecaseError::Workflow(WorkflowError::RestartedAttemptNotStarted(
                "spawn".into()
            ))
        )))
    );
}

#[test]
fn test_sessionを開く_初回実行前の打ち切りで失敗を通知し再試行できる() {
    // Given
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let entered = runtime.enter();
    let subscriptions = test_subscriptions();
    let mut changes = subscriptions.changes();
    let openings = failed_opening(subscriptions);
    let registered = openings.begin("agent").unwrap().registered();
    // When
    drop(registered);
    drop(entered);
    drop(runtime);
    let access = openings.access("agent", AgentSessionAvailability::Paused);
    let change = changes.try_recv();
    let retry = openings.begin("agent");
    // Then
    assert_eq!(
        access,
        AgentSessionAccess::Failed(AgentSessionOpenFailure::Procedure(
            AgentSessionLifecycleUsecaseError::Corrupt
        ))
    );
    assert!(matches!(change, Ok(StateChangeSource::SessionOpening(id)) if id == "agent"));
    assert!(retry.is_some());
}
