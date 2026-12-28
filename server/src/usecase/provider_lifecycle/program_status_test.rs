use super::super::test_helpers::program_status_fixture;
use super::super::test_helpers::Terminal;
use super::*;
use crate::domain::agent_session::AgentSessionActivity;
#[tokio::test]
async fn test_端末通知_古い世代を無視し取りこぼしを補っても停止後に同じ版を再反映しない() {
    // Given
    let (usecase, repository, _) = program_status_fixture(Arc::new(Terminal::default()), false);
    assert!(usecase.owner_for_change("key", 1).is_none());
    assert_eq!(*repository.activity.lock().unwrap(), None);
    // When
    usecase
        .reflect(&usecase.reconciliation_targets().next().unwrap(), "recover")
        .await
        .unwrap();
    // Then
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
    *repository.activity.lock().unwrap() = Some(AgentSessionActivity::AwaitingInstruction);
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "late")
        .await
        .unwrap();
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
        let result = usecase
            .reflect(&usecase.reconciliation_targets().next().unwrap(), request)
            .await;
        // Then
        assert_eq!(
            result,
            Err(ProviderLifecycleIngressUsecaseError::StorageUnavailable)
        );
    }
}

#[tokio::test]
async fn test_端末の再照合_会話ごとに反映結果を返す() {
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
    let mut results = Vec::new();
    for owner in usecase.reconciliation_targets() {
        results.push(usecase.reflect(&owner, "recover").await);
    }
    // Then
    assert_eq!(
        results,
        [
            Err(ProviderLifecycleIngressUsecaseError::StorageUnavailable),
            Err(ProviderLifecycleIngressUsecaseError::Conflict),
            Ok(()),
        ]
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
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "first")
        .await
        .unwrap();
    let initial = counts();
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "repeat")
        .await
        .unwrap();
    let repeated = counts();
    usecase
        .reflect(&usecase.reconciliation_targets().next().unwrap(), "recover")
        .await
        .unwrap();
    // Then
    assert_eq!(initial, (1, 1));
    assert_eq!(repeated, (2, 1));
    assert_eq!(counts(), (3, 1));
}
