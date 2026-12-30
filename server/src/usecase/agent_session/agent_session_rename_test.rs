use std::sync::{Arc, Mutex};

use super::{AgentSessionRenameError, AgentSessionRenameExecutor, AgentSessionRenameUsecase};
use crate::domain::agent_session::aggregates::{
    AgentSession, AgentSessionLifecycleEvent, AgentSessionMutationOutcome,
    AgentSessionRemovalAuthorization, AgentSessionTreeLocation,
};
use crate::domain::agent_session::repository::{
    AgentSessionRepository, AgentSessionRepositoryError, VersionedAgentSession,
};
use crate::domain::provider_lifecycle::{ProviderKind, ScopedProviderLifecycleEvent};
use crate::domain::workspace_tree::WorkspaceIdentity;

struct RenameRepository {
    session: Mutex<Option<VersionedAgentSession>>,
    saves: Mutex<usize>,
}

#[async_trait::async_trait]
impl AgentSessionRepository for RenameRepository {
    async fn find_for_activity(
        &self,
        _: &str,
    ) -> Result<
        Option<crate::domain::agent_session::SessionActivityRecording>,
        AgentSessionRepositoryError,
    > {
        panic!("unexpected activity read")
    }
    async fn save_activity(
        &self,
        _: crate::domain::agent_session::AcceptedActivityObservation,
        _: &str,
    ) -> Result<crate::domain::agent_session::SessionActivityRecording, AgentSessionRepositoryError>
    {
        panic!("unexpected activity write")
    }

    async fn create(
        &self,
        _session: AgentSession,
        _caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::InvalidRequest)
    }

    async fn create_with_lifecycle_events(
        &self,
        _session: AgentSession,
        _lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        _caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::InvalidRequest)
    }

    async fn find(
        &self,
        session_id: &str,
    ) -> Result<Option<VersionedAgentSession>, AgentSessionRepositoryError> {
        Ok(self
            .session
            .lock()
            .unwrap()
            .as_ref()
            .filter(|session| session.session().id() == session_id)
            .cloned())
    }

    async fn save(
        &self,
        session: VersionedAgentSession,
        _caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        let revision = session.revision();
        let mut session = session.into_session();
        if !matches!(
            session.take_uncommitted_events().as_slice(),
            [AgentSessionLifecycleEvent::SessionNodeRenamed { .. }]
        ) {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        *self.saves.lock().unwrap() += 1;
        let saved = VersionedAgentSession::restored(session, revision.saturating_add(1));
        *self.session.lock().unwrap() = Some(saved.clone());
        Ok(saved)
    }

    async fn remove(
        &self,
        _session: VersionedAgentSession,
        _authorization: AgentSessionRemovalAuthorization,
        _caller_request_id: &str,
    ) -> Result<(), AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::InvalidRequest)
    }
}

struct RenameNotifier {
    subscriptions: crate::usecase::state_subscription::StateSubscriptionUsecase,
    worktrees: crate::test_support::state_subscription::CapturingNotifier<String>,
}
impl Default for RenameNotifier {
    fn default() -> Self {
        let subscriptions = crate::test_support::state_subscription::test_subscriptions();
        let worktrees =
            crate::test_support::state_subscription::CapturingNotifier::worktrees(&subscriptions);
        Self {
            subscriptions,
            worktrees,
        }
    }
}

fn context() -> (
    Arc<RenameRepository>,
    Arc<RenameNotifier>,
    AgentSessionRenameUsecase,
) {
    context_with_cwd("/repo/worktree")
}

fn context_with_cwd(
    cwd: &str,
) -> (
    Arc<RenameRepository>,
    Arc<RenameNotifier>,
    AgentSessionRenameUsecase,
) {
    let mut session = AgentSession::create(
        "rename-session",
        WorkspaceIdentity::new("/repo/worktree"),
        cwd,
        ProviderKind::Claude,
        Default::default(),
        AgentSessionTreeLocation::session_tree_root("rename-session").unwrap(),
    )
    .unwrap();
    session.take_uncommitted_events();
    let repository = Arc::new(RenameRepository {
        session: Mutex::new(Some(VersionedAgentSession::restored(session, 1))),
        saves: Mutex::new(0),
    });
    let notifier = Arc::new(RenameNotifier::default());
    let usecase =
        AgentSessionRenameUsecase::new(repository.clone(), notifier.subscriptions.clone());
    (repository, notifier, usecase)
}

#[tokio::test]
async fn test_agent_session_rename_usecase_前後空白を落として保存しworktree通知する() {
    let (repository, notifier, usecase) = context();

    let outcome = usecase
        .rename("rename-session", "  release review  ")
        .await
        .unwrap();

    assert_eq!(outcome, AgentSessionMutationOutcome::Applied);
    assert_eq!(*repository.saves.lock().unwrap(), 1);
    assert_eq!(
        repository
            .session
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .session()
            .manual_name(),
        Some("release review")
    );
    assert_eq!(
        notifier.worktrees.lock().unwrap().as_slice(),
        &["/repo/worktree".to_string()]
    );
}

#[tokio::test]
async fn test_agent_session_rename_usecase_空白だけの名前を拒否し保存も通知もしない() {
    let (repository, notifier, usecase) = context();

    let result = usecase.rename("rename-session", " \t ").await;

    assert_eq!(result, Err(AgentSessionRenameError::InvalidOperation));
    assert_eq!(*repository.saves.lock().unwrap(), 0);
    assert!(notifier.worktrees.lock().unwrap().is_empty());
}

#[tokio::test]
async fn test_agent_session_rename_usecase_同じ名前なら保存も通知もしない() {
    let (repository, notifier, usecase) = context();
    usecase
        .rename("rename-session", "stable name")
        .await
        .unwrap();
    *repository.saves.lock().unwrap() = 0;
    notifier.worktrees.lock().unwrap().clear();

    let outcome = usecase
        .rename("rename-session", "stable name")
        .await
        .unwrap();

    assert_eq!(outcome, AgentSessionMutationOutcome::AlreadyApplied);
    assert_eq!(*repository.saves.lock().unwrap(), 0);
    assert!(notifier.worktrees.lock().unwrap().is_empty());
}

#[tokio::test]
async fn test_隔離通知_sessionの実行先と異なるworkspaceへrenameを通知する() {
    // Given
    let (_repository, notifier, usecase) =
        context_with_cwd("/repo-worktrees/.releash-isolated/node-a1");
    // When
    usecase.rename("rename-session", "updated").await.unwrap();
    // Then
    assert_eq!(
        notifier.worktrees.lock().unwrap().as_slice(),
        &["/repo/worktree"]
    );
}

mod classification_tests {
    #[test]
    fn test_session所有済みと保存競合を区別して伝播する() {
        use super::super::AgentSessionRepositoryError;

        // Given / When / Then
        for (source, expected) in [
            (
                AgentSessionRepositoryError::Conflict,
                super::super::AgentSessionRenameError::Conflict,
            ),
            (
                AgentSessionRepositoryError::ProviderSessionAlreadyOwned {
                    agent_session_id: "owner".into(),
                },
                super::super::AgentSessionRenameError::ProviderSessionAlreadyOwned,
            ),
        ] {
            assert_eq!(super::super::map_repository_error(source), expected);
        }
    }
}
