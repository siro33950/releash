use crate::domain::agent_session::services::AgentSessionService;
use crate::usecase::agent_session::test_helpers::{
    FakeThreadRepository, RecordingTerminal, RecordingTerminalInput,
};
use crate::usecase::agent_session::AgentSessionQueryService;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::adaptor::gateway::agent_session::{
    LocalAgentSessionQueryService, LocalAgentSessionRepository,
};
use crate::adaptor::gateway::local_event_store::{LocalEventStore, LocalEventStoreConfig};
use crate::adaptor::gateway::provider_lifecycle::{
    LocalProviderHookHealthRepository, LocalProviderLifecycleCredentialGateway,
    LocalProviderLifecycleEventRepository,
};
use crate::adaptor::gateway::workflow::fact_log::{self, FactLogReadBackend};
use crate::adaptor::gateway::workflow::workflow_host::WorkflowRuntimeDependencies;
use crate::adaptor::gateway::workflow::{
    ExecutionTreeArchiveFactRepository, WorkflowRuntimeCommandGateway,
};
use crate::adaptor::gateway::workspace_tree::SqliteWorkspaceTreeRepository;
use crate::domain::provider_lifecycle::{
    ArmedProviderLifecycle, ProviderKind, ProviderLifecycleIngressResult, ProviderLifecycleScope,
    ProviderLifecycleSignal, ProviderLifecycleSlotId,
};
pub use crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecution;
pub use crate::domain::workflow::NodeExecutionStatus;
use crate::domain::workflow::{IsolatedWorktree, IsolatedWorktreeService, NodeFact, WorkflowError};
use crate::domain::workflow::{ManagedWorktreeService, NodeExecutionId, NodeSessionLaunch};
pub use crate::provider_lifecycle_acceptance::{AcceptanceIngressResult, AcceptanceProvider};
use crate::usecase::agent_session::AgentSessionUsecase;
use crate::usecase::provider_lifecycle::{
    ProviderExecutionTreeStopCommand, ProviderHookHealthUsecase, ProviderLifecycleIngressUsecase,
    ProviderLifecycleUsecase,
};
use crate::usecase::workflow::command::SubmitOutputArtifact;
use crate::usecase::workflow::control_plane::WorkflowControlPlaneUsecase;
use crate::usecase::workflow::NodeSessionService;

use crate::usecase::workflow::WorkflowRuntimeUsecase;

pub struct AcceptanceLaunch(ArmedProviderLifecycle);

pub struct WorkflowReviewAcceptanceHost {
    store: Arc<LocalEventStore>,
    workflows_dir: std::path::PathBuf,
    runtime: Arc<WorkflowRuntimeUsecase>,
    sessions: Arc<AcceptanceSessions>,
    control: WorkflowControlPlaneUsecase,
    lifecycle: Arc<ProviderLifecycleUsecase>,
    ingress: ProviderLifecycleIngressUsecase,
}

impl WorkflowReviewAcceptanceHost {
    pub fn new(data_dir: &Path) -> Self {
        let work = crate::terminal_surface::initialize_background_work_for_acceptance();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            data_dir.into(),
            std::sync::Arc::new(crate::common::retry::RetryLimiter::new()),
        ))
        .unwrap();
        let execution_reads =
            crate::adaptor::gateway::workspace_tree::execution_reads::ExecutionReads::new(
                store.clone(),
            );
        let archives = Arc::new(ExecutionTreeArchiveFactRepository::new(store.clone()));
        let sessions = Arc::new(AcceptanceSessions::default());
        use crate::adaptor::gateway::workflow::{
            node_process::WorkflowNodeProcesses,
            prompt_file_repository::WorkflowPromptFileRepository,
            runtime_command_gateway::{
                ExecutionTreeFactRepository, NodeDefinitionIds, NodeExecutionIds,
            },
            WorkflowDefinitionFileRepository,
        };
        use crate::usecase::workflow::execution_progress::{
            ExecutionProgressDependencies, ExecutionProgressUsecase,
        };
        let workflows_dir = data_dir.join("acceptance-workflows");
        std::fs::create_dir_all(&workflows_dir).unwrap();
        let config = Arc::new(crate::adaptor::gateway::app_config::AppConfig::new(
            Default::default(),
            data_dir.join("config.json"),
        ));
        let dependencies = WorkflowRuntimeDependencies {
            store: Some(store.clone()),
            secrets: None,
            state_changes: crate::acceptance_test_support::state_subscriptions(),
        };
        let gateway = Arc::new(WorkflowRuntimeCommandGateway::new(
            dependencies.clone(),
            work.retrying.clone(),
        ));
        let processes = Arc::new(WorkflowNodeProcesses::with_git(
            Arc::new(crate::adaptor::gateway::repository::git::GitGateway::new(
                config.clone(),
            )),
            data_dir.into(),
            None,
        ));
        let prompts = Arc::new(WorkflowPromptFileRepository);
        let progress = ExecutionProgressUsecase::new(ExecutionProgressDependencies {
            retrying: work.retrying.clone(),
            trees: Arc::new(ExecutionTreeFactRepository::new(Some(store.clone()))),
            sessions: sessions.clone(),
            commands: processes.clone(),
            processes,
            isolated_worktrees: Arc::new(AcceptanceWorktrees),
            clock: gateway.clone(),
            secrets: gateway.clone(),
            node_execution_ids: Arc::new(NodeExecutionIds),
            definition_ids: Arc::new(NodeDefinitionIds),
            provider_events: gateway,
            daemon: crate::adaptor::gateway::daemon::serving(),
            state_changes: dependencies.state_changes.clone(),
        });
        let control = WorkflowControlPlaneUsecase::new(
            work.retrying.clone(),
            progress.clone(),
            config.clone(),
        );
        let runtime = Arc::new(WorkflowRuntimeUsecase::new_with_worktree_operations(work.retrying.clone(),
            progress, config, archives, Arc::new(crate::usecase::worktree_operation::WorktreeOperations::new(
                Arc::new(crate::adaptor::gateway::repository::worktree_operation::FileWorktreeOperationLocks::new(data_dir)))),
            crate::usecase::workspace_state::session_tabs::SessionTabsUsecase::new(
                Arc::new(crate::adaptor::gateway::workspace_state::WorkspaceStateStore::with_store(store.clone())),
                SqliteWorkspaceTreeRepository::with_reads(execution_reads.clone(), work.failures.clone()), dependencies.state_changes.clone()),
            Arc::new(crate::usecase::agent_session::test_helpers::FixedAvailability { available: true, checks: Default::default() }), prompts, crate::domain::workflow::DefinitionOrigins::new(
                crate::domain::workflow::WorkflowDirectory::new(workflows_dir.clone()),
                crate::test_support::integration::workflow::builtin_directory(),
            ),
            Arc::new(WorkflowDefinitionFileRepository), Arc::new(AcceptanceWorktrees)
        ));
        let repository = Arc::new(LocalAgentSessionRepository::new(store.clone()));
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(LocalProviderLifecycleEventRepository::new(
                work.retrying.clone(),
                store.clone(),
                store.installation_id().to_string(),
            )),
        ));
        let ingress = ProviderLifecycleIngressUsecase::new(
            std::sync::Arc::new(
                crate::adaptor::gateway::provider_lifecycle::LocalProviderPayloadInterpreter,
            ),
            std::sync::Arc::new(crate::adaptor::gateway::identity::RandomIdentityIssuer),
            lifecycle.clone(),
            Arc::new(AgentSessionUsecase::new(
                repository.clone(),
                Arc::new(FakeThreadRepository::default()),
                AgentSessionService::new(
                    Arc::new(RecordingTerminal::default()),
                    Arc::new(RecordingTerminalInput::default()),
                ),
                crate::usecase::workspace_state::test_support::test_session_tabs(),
            )),
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                LocalProviderHookHealthRepository::new(
                    store.clone(),
                    store.installation_id().to_string(),
                ),
            ))),
            (repository, runtime.clone()),
            dependencies.state_changes.clone(),
        );
        Self {
            store,
            workflows_dir,
            runtime,
            sessions,
            control,
            lifecycle,
            ingress,
        }
    }

    pub async fn start(&self, nodes: &str, worktree: &str) -> String {
        let name = format!("review-{}", uuid::Uuid::new_v4());
        std::fs::write(
            self.workflows_dir.join(format!("{name}.yml")),
            format!("\ndescription: test\nnodes:\n{nodes}"),
        )
        .unwrap();
        self.runtime
            .start_execution(crate::usecase::workflow::command::StartExecutionCommand {
                workflow_name: name,
                worktree_path: worktree.into(),
                request: None,
            })
            .await
            .unwrap()
    }

    pub async fn submit(&self, node_id: &str, value: serde_json::Value) {
        self.control
            .submit_output(
                NodeExecutionId::new(node_id.into()).unwrap(),
                Some(SubmitOutputArtifact {
                    contract: "result".into(),
                    value: crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(
                        value,
                    ),
                }),
            )
            .await
            .unwrap();
    }

    pub async fn stop_implementation(&self, tree: &str, node: &RuntimeNodeExecution) {
        let agent_session_id = self.connected_session(tree, node).await.unwrap();
        let conversation_after_stop =
            crate::domain::agent_session::aggregates::ConversationProgresses::default().stopped(
                &agent_session_id,
                None,
                crate::domain::agent_session::BackgroundWorkAtStop::NotReported,
            );
        let recorded = self
            .control
            .record_provider_stop(
                ProviderExecutionTreeStopCommand {
                    tree_id: tree.into(),
                    node_execution_id: node.id.to_string(),
                    binding_id: "binding".into(),
                    conversation_after_stop,
                },
                &[],
            )
            .await
            .unwrap();
        self.control
            .advance_after_provider_stop(recorded)
            .await
            .unwrap();
    }

    pub async fn arm(&self, session_id: &str, provider: AcceptanceProvider) -> AcceptanceLaunch {
        AcceptanceLaunch(
            self.lifecycle
                .arm(
                    ProviderLifecycleSlotId::new(session_id).unwrap(),
                    match provider {
                        AcceptanceProvider::Claude => ProviderKind::Claude,
                        AcceptanceProvider::Codex => ProviderKind::Codex,
                    },
                    ProviderLifecycleScope::new(session_id).unwrap(),
                )
                .await
                .unwrap(),
        )
    }

    pub async fn session_started(
        &self,
        launch: &AcceptanceLaunch,
        provider_session_id: &str,
    ) -> AcceptanceIngressResult {
        let armed = &launch.0;
        self.receive(
            armed,
            ProviderLifecycleSignal::session_started(
                armed.binding_id(),
                armed.provider(),
                armed.scope().clone(),
                provider_session_id,
                Some("/provider/rollout.jsonl"),
            )
            .unwrap(),
        )
        .await
    }

    pub async fn stop_observed(
        &self,
        launch: &AcceptanceLaunch,
        provider_session_id: &str,
    ) -> AcceptanceIngressResult {
        let armed = &launch.0;
        self.receive(
            armed,
            ProviderLifecycleSignal::stop_observed(
                armed.binding_id(),
                armed.provider(),
                armed.scope().clone(),
                provider_session_id,
                None,
            )
            .unwrap(),
        )
        .await
    }

    async fn receive(
        &self,
        armed: &ArmedProviderLifecycle,
        signal: ProviderLifecycleSignal,
    ) -> AcceptanceIngressResult {
        match self
            .ingress
            .receive(armed.slot_id(), armed.capability(), signal)
            .await
            .unwrap()
        {
            ProviderLifecycleIngressResult::Ignored => AcceptanceIngressResult::Ignored,
            ProviderLifecycleIngressResult::Applied => AcceptanceIngressResult::Applied,
            ProviderLifecycleIngressResult::Duplicate => AcceptanceIngressResult::Duplicate,
            ProviderLifecycleIngressResult::Rejected(reason) => AcceptanceIngressResult::Rejected {
                reason: format!("{reason:?}"),
            },
        }
    }

    pub async fn session_context(&self, session_id: &str) -> (String, Option<String>) {
        let session = LocalAgentSessionQueryService::new(self.store.clone())
            .get(session_id)
            .await
            .unwrap()
            .unwrap();
        (session.worktree_path, session.provider_session_id)
    }

    pub async fn connected_session(
        &self,
        tree: &str,
        node: &RuntimeNodeExecution,
    ) -> Option<String> {
        fact_log::fold_tree_from(&FactLogReadBackend::Live(self.store.clone()), tree)
            .await
            .unwrap()
            .unwrap()
            .aggregate
            .connected_session(&node.id)
            .map(str::to_owned)
    }

    pub async fn nodes(&self, tree: &str) -> Vec<RuntimeNodeExecution> {
        fact_log::fold_tree_from(&FactLogReadBackend::Live(self.store.clone()), tree)
            .await
            .unwrap()
            .unwrap()
            .aggregate
            .node_executions
            .clone()
    }

    pub async fn session_facts(&self, tree: &str, node_id: &str) -> (Vec<String>, usize) {
        let records = fact_log::read_tree_records(&self.store, tree)
            .await
            .unwrap();
        let mut provider_sessions = Vec::new();
        let mut stops = 0;
        for record in records
            .into_iter()
            .filter(|record| record.meta.node_execution_id == node_id)
        {
            match record.fact {
                NodeFact::SessionAttached(fact) => {
                    provider_sessions.extend(fact.provider_session_id)
                }
                NodeFact::StopReceived(_) => stops += 1,
                _ => {}
            }
        }
        (provider_sessions, stops)
    }

    pub fn launched_cwd(&self, node_id: &str) -> String {
        self.sessions
            .prepared
            .lock()
            .unwrap()
            .iter()
            .find(|(id, _)| id == node_id)
            .unwrap()
            .1
            .clone()
    }

    pub fn is_activated(&self, node_id: &str) -> bool {
        self.sessions
            .activated
            .lock()
            .unwrap()
            .iter()
            .any(|id| id == node_id)
    }
}

struct AcceptanceWorktrees;

#[async_trait::async_trait]
impl ManagedWorktreeService for AcceptanceWorktrees {
    async fn resolve(
        &self,
        path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, WorkflowError> {
        Ok(crate::domain::workflow::ManagedWorktree::new(
            path.into(),
            path.into(),
            crate::domain::workflow::RepositoryTrust::Undecided,
        ))
    }
    async fn has_repository_layer(
        &self,
        _: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, WorkflowError> {
        Ok(false)
    }
}

#[async_trait::async_trait]
impl IsolatedWorktreeService for AcceptanceWorktrees {
    async fn repository_root(&self, _path: &str) -> Result<String, WorkflowError> {
        Ok("/repo".into())
    }
    async fn exists(&self, _path: &str) -> Result<bool, crate::domain::failure::TechnicalFailure> {
        Ok(false)
    }
    async fn ensure_created(
        &self,
        _parent: &str,
        _worktree: &IsolatedWorktree,
    ) -> Result<(), WorkflowError> {
        Ok(())
    }
}

#[derive(Default)]
struct AcceptanceSessions {
    prepared: Mutex<Vec<(String, String)>>,
    activated: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl NodeSessionService for AcceptanceSessions {
    async fn prepare(
        &self,
        launch: &NodeSessionLaunch,
    ) -> Result<crate::domain::workflow::PreparedNodeSession, WorkflowError> {
        let id = launch.node_execution_id().to_string();
        self.prepared
            .lock()
            .unwrap()
            .push((id.clone(), launch.worktree_path().to_owned()));
        Ok(
            crate::domain::workflow::entities::workflow_execution::test_helpers::prepared_session(
                launch,
                format!("agent-{id}"),
            ),
        )
    }
    async fn activate(
        &self,
        prepared: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        let node = prepared.node_execution_id();
        self.activated.lock().unwrap().push(node.to_string());
        Ok(())
    }
    async fn stop(&self, _: &str, _: &NodeExecutionId) -> Result<(), WorkflowError> {
        Ok(())
    }
    async fn dispatch_continuation(
        &self,
        _: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<(), WorkflowError> {
        unreachable!("adjudication has not completed")
    }
    async fn has_recoverable_conversation(&self, _session: &str) -> Result<bool, WorkflowError> {
        unreachable!("no session recovery in this scenario")
    }
    async fn resume(&self, _session: &str, _node: &NodeExecutionId) -> Result<(), WorkflowError> {
        unreachable!("no session recovery in this scenario")
    }
    async fn rollback(
        &self,
        _: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        unreachable!("no session rollback in this scenario")
    }
}
