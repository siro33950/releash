use super::super::test_helpers::program_status_fixture;
use super::super::test_helpers::Terminal;
use super::*;
use crate::domain::agent_session::AgentSessionActivity;
#[tokio::test]
async fn test_端末通知_古い世代を無視し取りこぼしを補っても停止後に同じ版を再反映しない() {
    // Given
    let (usecase, repository, _) = program_status_fixture(Arc::new(Terminal::default()), false);
    usecase.observe_change("key", 1, "old").await.unwrap();
    assert_eq!(*repository.activity.lock().unwrap(), None);
    // When
    usecase.reconcile("recover").await.unwrap();
    // Then
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
    *repository.activity.lock().unwrap() = Some(AgentSessionActivity::AwaitingInstruction);
    usecase.observe_change("key", 2, "late").await.unwrap();
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingInstruction)
    );
}

#[tokio::test]
async fn test_端末通知_保存に失敗した版は再度保存を試みる() {
    // Given
    let (usecase, _, _) = program_status_fixture(Arc::new(Terminal::default()), true);
    for request in ["first", "retry"] {
        // When
        let result = usecase.reconcile(request).await;
        // Then
        assert_eq!(
            result,
            Err(ProviderLifecycleIngressUsecaseError::StorageUnavailable)
        );
    }
}

#[tokio::test]
async fn test_端末の再照合_失敗後も残りの会話に反映し最初の失敗を返す() {
    use crate::domain::agent_session::repository::AgentSessionRepositoryError;
    use crate::domain::terminal_surface::TerminalSurfaceOwner;
    use crate::domain::workspace_tree::WorkspaceIdentity;
    // Given
    let owners = ["first", "second", "session"]
        .into_iter()
        .map(|id| TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), id).unwrap())
        .collect();
    let (usecase, repository, _) = program_status_fixture(
        Arc::new(Terminal {
            owners,
            ..Default::default()
        }),
        false,
    );
    repository.reads.lock().unwrap().errors = [
        ("first".into(), AgentSessionRepositoryError::Unavailable),
        ("second".into(), AgentSessionRepositoryError::Conflict),
    ]
    .into();
    // When
    let result = usecase.reconcile("recover").await;
    // Then
    assert_eq!(
        result,
        Err(ProviderLifecycleIngressUsecaseError::StorageUnavailable)
    );
    assert!(repository.reads.lock().unwrap().errors.is_empty());
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
}

#[tokio::test]
async fn test_端末通知_版を毎回読み未反映のときだけ記録の本体を一度読む() {
    use std::sync::atomic::Ordering;
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, _, _) = program_status_fixture(terminal.clone(), false);
    let counts = || {
        (
            terminal.version_reads.load(Ordering::SeqCst),
            terminal.status_reads.load(Ordering::SeqCst),
        )
    };
    // When
    usecase.observe_change("key", 2, "first").await.unwrap();
    let initial = counts();
    usecase.observe_change("key", 2, "repeat").await.unwrap();
    let repeated = counts();
    usecase.reconcile("recover").await.unwrap();
    // Then
    assert_eq!(initial, (1, 1));
    assert_eq!(repeated, (2, 1));
    assert_eq!(counts(), (3, 1));
}
