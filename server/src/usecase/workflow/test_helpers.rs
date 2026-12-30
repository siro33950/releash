use crate::domain::workflow::entities::workflow_execution::{
    test_helpers::prepared_session, SessionContinuation,
};
use crate::domain::workflow::{
    ExecutionTreeArchiveRepository, NodeSessionLaunch, PreparedNodeSession, WorkflowError,
};
pub struct NoopArchiveRepository;

#[async_trait::async_trait]
impl ExecutionTreeArchiveRepository for NoopArchiveRepository {
    async fn location(
        &self,
        id: &str,
    ) -> Result<crate::domain::workflow::ExecutionTreeArchiveCandidate, WorkflowError> {
        Ok(crate::domain::workflow::ExecutionTreeArchiveCandidate {
            execution_id: id.into(),
            worktree_path: "/tmp/wt".into(),
            workspace_identity: "/tmp/wt".into(),
            repository_root: None,
        })
    }
    fn worktree_identity(&self, path: &str) -> Result<String, WorkflowError> {
        Ok(crate::domain::git::normalize_repo_path(path))
    }
    async fn record_repository_root(&self, _: &str, _: &str, _: f64) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn candidate_page(
        &self,
        _: Option<&str>,
    ) -> Result<Vec<crate::domain::workflow::ExecutionTreeArchiveCandidate>, WorkflowError> {
        unreachable!()
    }

    async fn worktree_target_page(
        &self,
        _: &str,
        _: Option<&str>,
    ) -> Result<Vec<crate::domain::workflow::ExecutionTreeArchiveCandidate>, WorkflowError> {
        unreachable!()
    }
    async fn archive(
        &self,
        _execution_id: &crate::domain::workflow::ExecutionTreeId,
        _archived_at: f64,
    ) -> Result<(), WorkflowError> {
        Ok(())
    }

    async fn restore(
        &self,
        _execution_id: &crate::domain::workflow::ExecutionTreeId,
        _restored_at: f64,
    ) -> Result<(), WorkflowError> {
        Ok(())
    }
}

use crate::usecase::workflow::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct FakePromptFileRepository {
    pub located: Mutex<Vec<DefinitionOrigins>>,
    pub read: Mutex<Vec<OriginFile>>,
    pub unreadable_user: Mutex<std::collections::HashSet<String>>,
    pub prompts: Mutex<HashMap<String, String>>,
    pub repository_prompts: Mutex<HashMap<String, String>>,
    pub builtin_paths: Mutex<std::collections::HashSet<String>>,
}

use crate::domain::workflow::{
    CatalogEntry, DefinitionOrigin, DefinitionOrigins, OriginFile, ParsedDefinition, PromptFile,
    PromptPath, WorkflowCatalog, WorkflowDirectory,
};
pub fn test_origins() -> DefinitionOrigins {
    DefinitionOrigins::new(
        WorkflowDirectory::new("/workflows".into()),
        "/builtin".into(),
    )
}
#[async_trait::async_trait]
impl PromptFileRepository for FakePromptFileRepository {
    async fn locate(
        &self,
        origins: &DefinitionOrigins,
        path: &PromptPath,
    ) -> Result<std::collections::BTreeSet<DefinitionOrigin>, WorkflowError> {
        self.located.lock().unwrap().push(origins.clone());
        let mut found = std::collections::BTreeSet::new();
        if self.builtin_paths.lock().unwrap().contains(path.as_str()) {
            found.insert(DefinitionOrigin::Builtin);
        }
        if self.unreadable_user.lock().unwrap().contains(path.as_str())
            || (found.is_empty() && self.prompts.lock().unwrap().contains_key(path.as_str()))
        {
            found.insert(DefinitionOrigin::User);
        }
        if origins.directories()[0].origin() == DefinitionOrigin::Repository
            && self
                .repository_prompts
                .lock()
                .unwrap()
                .contains_key(path.as_str())
        {
            found.insert(DefinitionOrigin::Repository);
        }
        Ok(found)
    }
    async fn get(&self, file: &OriginFile) -> Result<PromptFile, WorkflowError> {
        self.read.lock().unwrap().push(file.clone());
        if file.origin() == DefinitionOrigin::User
            && self
                .unreadable_user
                .lock()
                .unwrap()
                .contains(file.relative_path())
        {
            return Err(WorkflowError::technical("unreadable user prompt"));
        }
        let contents = if file.origin() == DefinitionOrigin::Repository {
            &self.repository_prompts
        } else {
            &self.prompts
        };
        contents
            .lock()
            .unwrap()
            .get(file.relative_path())
            .map(|content| PromptFile::restore(file.clone(), content.clone()))
            .ok_or_else(|| WorkflowError::NotFound(file.relative_path().into()))
    }
}
#[cfg(test)]
pub(crate) mod startup {
    use crate::domain::workflow::entities::workflow_execution::ExecutionTree;
    use crate::domain::workflow::repository::WorkflowStartupRepository;
    use crate::domain::workflow::WorkflowError;
    use crate::domain::workflow::{
        ExecutionTreeId, ExecutionTreeRepository, ExecutionTreeRevision, NodeExecutionId,
        PendingNodeFact,
    };
    use crate::usecase::workflow::execution_progress::ExecutionProgressUsecase;
    use std::sync::Arc;
    pub(crate) const FIRST: &str = "00000000-0000-4000-8000-000000000001";
    pub(crate) const SECOND: &str = "00000000-0000-4000-8000-000000000002";

    #[async_trait::async_trait]
    pub(crate) trait RecoveryRead: Send + Sync {
        async fn read(&self, tree: &str) -> Result<(), WorkflowError>;
    }

    struct RecoveryTrees<T>(Arc<T>);

    #[async_trait::async_trait]
    impl<T: RecoveryRead> ExecutionTreeRepository for RecoveryTrees<T> {
        fn next_id(&self) -> ExecutionTreeId {
            unreachable!()
        }
        async fn find_started_prompts<'a>(
            &self,
            _: &'a crate::domain::workflow::entities::workflow_execution::ExecutionTree,
        ) -> Result<crate::domain::workflow::StartedPrompts<'a>, WorkflowError> {
            unreachable!()
        }
        async fn append_start(
            &self,
            _: &crate::domain::workflow::ExecutionTreeStart<'_>,
        ) -> Result<(), WorkflowError> {
            unreachable!()
        }
        async fn find(
            &self,
            id: &ExecutionTreeId,
        ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
            self.0.read(id.as_str()).await?;
            Ok(None)
        }
        async fn find_tree_id_of_node(
            &self,
            _: &NodeExecutionId,
        ) -> Result<Option<ExecutionTreeId>, WorkflowError> {
            unreachable!()
        }
        async fn append(
            &self,
            _: &ExecutionTreeId,
            _: ExecutionTreeRevision,
            _: &[PendingNodeFact],
        ) -> Result<ExecutionTreeRevision, WorkflowError> {
            unreachable!()
        }
    }

    pub(crate) fn progress<T: RecoveryRead + 'static>(reads: Arc<T>) -> ExecutionProgressUsecase {
        super::test_progress(
            Arc::new(RecoveryTrees(reads)),
            crate::test_support::state_subscription::test_subscriptions(),
            Arc::new(crate::usecase::workflow::test_helpers::TestWorkflowServices),
        )
    }

    use std::sync::Mutex;
    pub(crate) struct Repository;
    #[async_trait::async_trait]
    impl WorkflowStartupRepository for Repository {
        async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError> {
            Ok(vec![FIRST.into()])
        }
    }

    pub(crate) struct Startup {
        pub(crate) calls: Mutex<Vec<String>>,
        pub(crate) failure: Option<&'static str>,
        pub(crate) conflict: bool,
        pub(crate) temporary: bool,
    }

    impl Startup {
        pub(crate) fn record(&self, call: String) -> Result<(), WorkflowError> {
            let first = !self.calls.lock().unwrap().contains(&call);
            self.calls.lock().unwrap().push(call.clone());
            if self.failure == Some(call.as_str()) && (!(self.conflict || self.temporary) || first)
            {
                if self.temporary {
                    Err(WorkflowError::Technical(
                        crate::domain::workflow::WorkflowTechnicalFailure::Store(
                            crate::domain::failure::StorageFailure::from(
                                crate::domain::local_event::CommitBatchError::QueueBusy,
                            )
                            .with_message(call),
                        ),
                    ))
                } else if self.conflict {
                    Err(WorkflowError::Conflict(call))
                } else {
                    Err(WorkflowError::technical(call))
                }
            } else {
                Ok(())
            }
        }
    }

    #[async_trait::async_trait]
    impl WorkflowStartupRepository for Startup {
        async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError> {
            self.record("list".into())?;
            Ok([FIRST, SECOND].map(String::from).into())
        }
    }

    #[async_trait::async_trait]
    impl RecoveryRead for Startup {
        async fn read(&self, tree_id: &str) -> Result<(), WorkflowError> {
            tokio::task::yield_now().await;
            self.record(format!("reconcile:{tree_id}"))
        }
    }

    pub(crate) struct ConflictingStartup {
        pub(crate) conflicts: usize,
        pub(crate) calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl RecoveryRead for ConflictingStartup {
        async fn read(&self, _tree_id: &str) -> Result<(), WorkflowError> {
            if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < self.conflicts {
                Err(WorkflowError::Conflict("head advanced".into()))
            } else {
                Ok(())
            }
        }
    }

    #[derive(Default)]
    pub(crate) struct FailedStartup(pub(crate) std::sync::atomic::AtomicUsize);

    #[async_trait::async_trait]
    impl RecoveryRead for FailedStartup {
        async fn read(&self, _: &str) -> Result<(), WorkflowError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(WorkflowError::technical("advancement failed"))
        }
    }

    pub(crate) struct FailingStartupList(pub(crate) WorkflowError);

    #[async_trait::async_trait]
    impl WorkflowStartupRepository for FailingStartupList {
        async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError> {
            Err(self.0.clone())
        }
    }
}

use crate::domain::workflow::{WorkflowDefinition, WorkflowDefinitionRepository};
#[derive(Default)]
pub struct FakeDefinitionRepository {
    pub catalog_origins: Mutex<Vec<DefinitionOrigins>>,
    pub reads: Mutex<Vec<CatalogEntry>>,
    pub definitions: Mutex<HashMap<String, WorkflowDefinition>>,
    pub read_error: Mutex<Option<String>>,
}

impl FakeDefinitionRepository {
    pub fn insert(&self, name: &str, definition: WorkflowDefinition) {
        self.definitions
            .lock()
            .unwrap()
            .insert(name.to_owned(), definition);
    }
}

#[async_trait::async_trait]
impl WorkflowDefinitionRepository for FakeDefinitionRepository {
    async fn catalog(&self, origins: &DefinitionOrigins) -> Result<WorkflowCatalog, WorkflowError> {
        self.catalog_origins.lock().unwrap().push(origins.clone());
        if let Some(message) = self.read_error.lock().unwrap().as_ref() {
            return Err(WorkflowError::technical(message.clone()));
        }
        let directories = origins.directories();
        Ok(WorkflowCatalog::new(
            self.definitions
                .lock()
                .unwrap()
                .values()
                .filter(|d| {
                    directories
                        .iter()
                        .any(|dir| dir.origin() == d.entry().origin())
                })
                .flat_map(|d| d.entry().files().iter().map(|f| f.file().clone()))
                .collect(),
        ))
    }
    async fn get(
        &self,
        _: &crate::domain::workflow::DefinitionOrigins,
        entry: &CatalogEntry,
    ) -> Result<WorkflowDefinition, WorkflowError> {
        self.reads.lock().unwrap().push(entry.clone());
        self.definitions
            .lock()
            .unwrap()
            .values()
            .find(|definition| definition.entry().files() == entry.files())
            .cloned()
            .ok_or_else(|| WorkflowError::NotFound(entry.name().into()))
    }
}
#[cfg(test)]
impl FakeDefinitionRepository {
    pub fn seed(&self, name: &str, definition: crate::domain::workflow::WorkflowDefinition) {
        self.insert(name, definition);
    }
    pub fn get_saved(&self, name: &str) -> Option<crate::domain::workflow::WorkflowDefinition> {
        self.definitions.lock().unwrap().get(name).cloned()
    }
}

pub(crate) fn definition(
    content: crate::domain::workflow::WorkflowDefinitionContent,
) -> WorkflowDefinition {
    definition_in(&test_origins(), content)
}

pub(crate) fn definition_in(
    origins: &DefinitionOrigins,
    content: crate::domain::workflow::WorkflowDefinitionContent,
) -> WorkflowDefinition {
    let file = origins.directories()[0]
        .child(&format!("{}.yml", content.name))
        .unwrap();
    let entry = WorkflowCatalog::new(vec![file]).entries()[0].clone();
    WorkflowDefinition::restore(entry, |_| ParsedDefinition::Valid {
        content,
        node_spans: Default::default(),
    })
}
pub(crate) fn test_progress(
    trees: std::sync::Arc<dyn crate::domain::workflow::ExecutionTreeRepository>,
    state_changes: crate::usecase::state_subscription::StateSubscriptionUsecase,
    isolated_worktrees: std::sync::Arc<dyn crate::domain::workflow::IsolatedWorktreeService>,
) -> crate::usecase::workflow::execution_progress::ExecutionProgressUsecase {
    test_progress_with_sessions(
        Arc::new(UnusedSessions),
        trees,
        state_changes,
        isolated_worktrees,
    )
}

pub(crate) fn test_progress_with_sessions(
    sessions: Arc<dyn NodeSessionService>,
    trees: std::sync::Arc<dyn crate::domain::workflow::ExecutionTreeRepository>,
    state_changes: crate::usecase::state_subscription::StateSubscriptionUsecase,
    isolated_worktrees: std::sync::Arc<dyn crate::domain::workflow::IsolatedWorktreeService>,
) -> crate::usecase::workflow::execution_progress::ExecutionProgressUsecase {
    use crate::usecase::workflow::execution_progress::{
        ExecutionProgressDependencies, ExecutionProgressUsecase,
    };
    use std::sync::Arc;
    let retrying = crate::test_support::retry::test_retrying();

    let services = Arc::new(TestWorkflowServices);
    ExecutionProgressUsecase::new(ExecutionProgressDependencies {
        retrying,
        trees,
        sessions,
        commands: services.clone(),
        processes: services.clone(),
        isolated_worktrees,
        clock: services.clone(),
        secrets: services.clone(),
        node_execution_ids: services.clone(),
        definition_ids: services.clone(),
        provider_events: services,
        daemon: crate::test_support::daemon::serving(),
        state_changes,
    })
}

pub const EFFECT_AGENT_SESSION_ID: &str = "agent-session-effect-test";

#[derive(Default)]
pub struct RecordingWorkflowAgentSessions {
    pub stop_calls: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    pub prepare_calls: Arc<std::sync::Mutex<Vec<NodeSessionLaunch>>>,
    pub provider_running_checks: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    pub recovery_fails: Arc<std::sync::atomic::AtomicBool>,
    pub failing_agent_session_id: String,
}

#[async_trait::async_trait]
impl NodeSessionService for RecordingWorkflowAgentSessions {
    async fn has_recoverable_conversation(&self, _id: &str) -> Result<bool, WorkflowError> {
        Ok(true)
    }

    async fn prepare(
        &self,
        launch: &NodeSessionLaunch,
    ) -> Result<PreparedNodeSession, WorkflowError> {
        self.prepare_calls.lock().unwrap().push(launch.clone());
        Ok(prepared_session(launch, EFFECT_AGENT_SESSION_ID.to_owned()))
    }

    async fn activate(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
        Ok(())
    }

    async fn dispatch_continuation(&self, _: &SessionContinuation) -> Result<(), WorkflowError> {
        panic!("unexpected continuation")
    }

    async fn resume(
        &self,
        node_session_id: &str,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        self.provider_running_checks
            .lock()
            .unwrap()
            .push((node_execution_id.to_string(), node_session_id.to_string()));
        if self
            .recovery_fails
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(WorkflowError::AgentSessionRejected(
                "intentional provider recovery failure".to_string(),
            ));
        }
        Ok(())
    }

    async fn stop(
        &self,
        node_session_id: &str,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        self.stop_calls
            .lock()
            .unwrap()
            .push((node_execution_id.to_string(), node_session_id.to_string()));
        if node_session_id == self.failing_agent_session_id {
            return Err(WorkflowError::AgentSessionRejected(
                "intentional stop failure".to_string(),
            ));
        }
        Ok(())
    }

    async fn rollback(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
        Ok(())
    }
}

struct UnusedSessions;
#[async_trait::async_trait]
impl crate::usecase::workflow::NodeSessionService for UnusedSessions {
    async fn prepare(
        &self,
        _: &crate::domain::workflow::NodeSessionLaunch,
    ) -> Result<crate::domain::workflow::PreparedNodeSession, WorkflowError> {
        unreachable!()
    }

    async fn activate(
        &self,
        _: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }

    async fn rollback(
        &self,
        _: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }

    async fn resume(
        &self,
        _: &str,
        _: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }

    async fn dispatch_continuation(
        &self,
        _: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }

    async fn has_recoverable_conversation(&self, _: &str) -> Result<bool, WorkflowError> {
        unreachable!()
    }

    async fn stop(
        &self,
        _: &str,
        _: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
}

use crate::domain::workflow as wf;
pub(crate) struct TestWorkflowServices;

impl wf::NodeDefinitionIdSource for TestWorkflowServices {
    fn next_id(&self) -> wf::NodeDefinitionId {
        wf::NodeDefinitionId::new(uuid::Uuid::new_v4().to_string()).unwrap()
    }
}

impl wf::NodeExecutionIdSource for TestWorkflowServices {
    fn next_id(&self) -> wf::NodeExecutionId {
        wf::NodeExecutionId::new(uuid::Uuid::new_v4().to_string()).unwrap()
    }
}

impl wf::WorkflowClock for TestWorkflowServices {
    fn now(&self) -> f64 {
        1.0
    }
}

impl wf::SecretValueSource for TestWorkflowServices {
    fn secret_values(&self) -> Vec<String> {
        Vec::new()
    }
}

#[async_trait::async_trait]
impl wf::IsolatedWorktreeService for TestWorkflowServices {
    async fn repository_root(&self, path: &str) -> Result<String, WorkflowError> {
        Ok(path.into())
    }
    async fn exists(&self, _: &str) -> Result<bool, crate::domain::failure::TechnicalFailure> {
        Ok(true)
    }
    async fn ensure_created(&self, _: &str, _: &wf::IsolatedWorktree) -> Result<(), WorkflowError> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl wf::ManagedWorktreeService for TestWorkflowServices {
    async fn resolve(
        &self,
        path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, WorkflowError> {
        Ok(crate::domain::workflow::ManagedWorktree::new(
            path.into(),
            path.into(),
            match path {
                "/trusted" => wf::RepositoryTrust::Trusted,
                "/declined" => wf::RepositoryTrust::Declined,
                _ => wf::RepositoryTrust::Undecided,
            },
        ))
    }
    async fn has_repository_layer(
        &self,
        tree: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, WorkflowError> {
        match tree.path() {
            "/declined" | "/undecided" => {
                Err(WorkflowError::technical("layer metadata unavailable"))
            }
            path => Ok(path == "/trusted"),
        }
    }
}

impl wf::NodeProcessReader for TestWorkflowServices {
    fn presence(
        &self,
        _: &str,
        _: &wf::NodeExecutionId,
        _: wf::NodeKindName,
        _: Option<&str>,
    ) -> Result<wf::NodeProcessPresence, WorkflowError> {
        Ok(wf::NodeProcessPresence::ConfirmedAbsent)
    }
}

#[async_trait::async_trait]
impl wf::CommandProcessService for TestWorkflowServices {
    fn start(&self, _: &wf::CommandLaunch) -> Result<wf::SpawnedCommand, WorkflowError> {
        unreachable!()
    }
    async fn wait_exit(&self, _: &wf::NodeExecutionId) -> wf::CommandExit {
        unreachable!()
    }
    fn stop(&self, _: &wf::NodeExecutionId) {
        unreachable!()
    }
    fn abort(&self, _: &wf::NodeExecutionId) {
        unreachable!()
    }
}

use crate::domain::provider_lifecycle::{
    ProviderLifecycleEventRepository, ProviderLifecycleRepositoryError, ProviderLifecycleScope,
    ScopedProviderLifecycleEvent,
};

#[async_trait::async_trait]
impl ProviderLifecycleEventRepository for TestWorkflowServices {
    async fn append(
        &self,
        _: Vec<ScopedProviderLifecycleEvent>,
    ) -> Result<(), ProviderLifecycleRepositoryError> {
        Ok(())
    }
    async fn load_scope(
        &self,
        _: &ProviderLifecycleScope,
    ) -> Result<Vec<ScopedProviderLifecycleEvent>, ProviderLifecycleRepositoryError> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
pub(crate) fn unreadable(name: &str, error: &str) -> ParsedDefinition {
    use crate::domain::workflow::value_objects::diagnostic::DiagnosticItem;
    ParsedDefinition::Invalid(vec![DiagnosticItem {
        kind: crate::domain::workflow::DiagnosticKind::Syntax,
        span: None,
        message: format!("ワークフロー '{name}' の読み込みに失敗: {error}"),
        workflow_name: None,
        node_name: None,
        prompt: None,
        field: None,
        file: None,
    }])
}
