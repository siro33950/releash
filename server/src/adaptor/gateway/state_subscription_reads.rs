use crate::usecase::state_subscription::SubscriptionTarget;
use crate::usecase::state_subscription::{
    StateReadError, StateSubscriptionRead, WorkspaceStateReads,
};

pub struct StateSubscriptionReads(pub WorkspaceStateReads);

#[async_trait::async_trait]
impl StateSubscriptionRead for StateSubscriptionReads {
    async fn ensure_managed_worktree(&self, path: &str) -> Result<(), StateReadError> {
        self.0.ensure_managed_worktree(path).await
    }
    async fn read(
        &self,
        target: &SubscriptionTarget,
    ) -> Result<crate::usecase::state_subscription::StateValue, StateReadError> {
        use SubscriptionTarget as T;
        if matches!(
            target,
            T::ExecutionOverview
                | T::DaemonInfo
                | T::WorkflowExecution(_)
                | T::WorkflowOutput(..)
                | T::NodeArtifact(_)
                | T::ReviewSessionThreads(..)
                | T::ReviewWorktreeThreads(..)
                | T::ReviewSessionThread(..)
                | T::ReviewSessionThreadHistory(..)
                | T::Workspaces
                | T::Workflows(_)
                | T::WorkflowNames(_)
                | T::Workflow(..)
                | T::Prompts(..)
                | T::PromptFile(..)
                | T::Diagnostics(_)
                | T::RepositoryLayer(_)
                | T::SessionTab(_)
                | T::SessionHistory(..)
                | T::ArchivedHistory(..)
                | T::NodeDetail(..)
                | T::ProviderUsage
                | T::ProviderHookHealth
                | T::WorkspaceState(..)
                | T::RepositoryGroupState(_)
                | T::CheckLog(..)
        ) {
            return crate::common::telemetry::observe_result_async(
                self.0.read(target),
                |result, _| {
                    if let Ok(crate::usecase::state_subscription::StateValue::WorkspaceState(
                        _,
                        _,
                        _,
                        Some(error),
                    )) = result
                    {
                        log::warn!(
                            "Session tab reference migration was not saved for {target:?}: {error}"
                        );
                    }
                },
            )
            .await;
        }
        let reads = self.0.clone();
        let target = target.clone();
        crate::common::operation_context::spawn_blocking(move || reads.read_blocking(&target))
            .await
            .map_err(task_error)?
    }
    async fn refresh_external(&self, target: &SubscriptionTarget) -> Result<(), StateReadError> {
        self.0.refresh_external_blocking(target).await
    }
    async fn refresh_changed(&self, target: &SubscriptionTarget) -> Result<(), StateReadError> {
        self.0.refresh_changed(target).await
    }
    fn acquire_external(&self, target: &SubscriptionTarget) {
        self.0.acquire_external(target);
    }
    fn release_external(&self, target: &SubscriptionTarget) {
        self.0.release_external(target);
    }
    fn repositories(&self) -> Vec<String> {
        self.0.repositories()
    }
    fn watch_paths(
        &self,
    ) -> (
        Vec<String>,
        Vec<(String, crate::domain::failure::WorkFailure)>,
    ) {
        self.0.watch_paths()
    }
    fn review_comments_dir(&self) -> String {
        self.0.review_comments_dir()
    }
    fn workflows_dir(&self) -> String {
        self.0.workflows_dir()
    }
}
fn task_error(error: tokio::task::JoinError) -> StateReadError {
    StateReadError::from_error(crate::domain::failure::TechnicalFailure::from(error))
}
