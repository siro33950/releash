use std::path::PathBuf;
use std::sync::Arc;

use crate::adaptor::gateway::agent_session::{
    LocalAgentSessionHistoryGateway, LocalAgentSessionHistoryQueryService,
    LocalAgentSessionQueryService, LocalAgentSessionRepository, LocalProviderAgentLaunchGateway,
};
use crate::adaptor::gateway::provider_lifecycle::{
    LocalProviderHookHealthFailureQuery, LocalProviderHookHealthRepository,
    LocalProviderLifecycleCredentialGateway, LocalProviderLifecycleEventRepository,
};
use crate::domain::agent_session::{ProviderAvailabilityReader, ProviderExecutableProbeGateway};
use crate::domain::app_config::AppConfigRepository;
use crate::usecase::agent_session::{
    AgentSessionExitUsecase, AgentSessionHistoryReadUsecase, AgentSessionInitialInstructionUsecase,
    AgentSessionLaunchUsecase, AgentSessionLifecycleUsecase, AgentSessionQueryService,
    AgentSessionReadUsecase, AgentSessionRenameUsecase, AgentSessionUsecase, ProviderAgentRuntime,
    ProviderAvailabilityUsecase, ProviderAvailabilityUsecaseError,
    ProviderSessionTitleIngestionUsecase, StartedExecutionTreeRegistrationError,
};
use crate::usecase::provider_lifecycle::{
    ProviderExecutionTreeStopCommand, ProviderExecutionTreeStopTransaction,
    ProviderHookHealthReadUsecase, ProviderHookHealthUsecase, ProviderLifecycleIngressUsecase,
    ProviderLifecycleIngressUsecaseError, ProviderLifecycleUsecase,
};
use crate::usecase::state_subscription::StateSubscriptionUsecase;
use crate::usecase::terminal_surface::application::TerminalSurfaceApplication;

pub struct AgentSessionCompositionInput {
    pub failures: Arc<dyn crate::domain::failure::FailureRecordRepository>,
    pub session_tabs: crate::usecase::workspace_state::session_tabs::SessionTabsUsecase,
    pub launch_retention:
        tokio::sync::mpsc::UnboundedSender<crate::usecase::agent_session::LaunchRetention>,
    pub retrying: Arc<crate::usecase::retry::Retrying>,
    pub state_publisher: Option<crate::usecase::state_subscription::StateSubscriptionUsecase>,
    pub execution_reads:
        Arc<crate::adaptor::gateway::workspace_tree::execution_reads::ExecutionReads>,
    pub data_dir: PathBuf,
    pub provider_executable_config: Arc<dyn AppConfigRepository>,
    pub git: Arc<dyn crate::domain::git::GitService>,
    pub config_mutation: Arc<parking_lot::Mutex<()>>,
    pub provider_executable_probe: Arc<dyn ProviderExecutableProbeGateway>,
    pub claude_config_dir: PathBuf,
    pub codex_home: PathBuf,
    pub cli_binary: String,
    pub hook_token: Arc<str>,
    pub terminal: Arc<TerminalSurfaceApplication>,
    pub subscriptions: StateSubscriptionUsecase,
}

pub struct AgentSessionComposition {
    pub(crate) provider_lifecycle: Arc<ProviderLifecycleUsecase>,
    pub(crate) sessions: Arc<AgentSessionUsecase>,
    pub(crate) usage: Arc<crate::usecase::provider_usage::ProviderUsageUsecase>,
    pub(crate) history_read: Arc<AgentSessionHistoryReadUsecase>,
    pub(crate) provider_session_title_ingestion: Arc<ProviderSessionTitleIngestionUsecase>,
    pub(crate) rename: Arc<AgentSessionRenameUsecase>,
    pub(crate) hook_health_read: Arc<ProviderHookHealthReadUsecase>,
    pub(crate) lifecycle_ingress: Arc<ProviderLifecycleIngressUsecase>,
    pub launch: Arc<AgentSessionLaunchUsecase>,
    pub initial_instruction: Arc<AgentSessionInitialInstructionUsecase>,
    pub lifecycle: Arc<AgentSessionLifecycleUsecase>,
    pub(crate) program_status:
        Arc<crate::usecase::provider_lifecycle::ProviderProgramStatusUsecase>,
    pub(crate) exit: Arc<AgentSessionExitUsecase>,
    pub(crate) read: Arc<AgentSessionReadUsecase>,
    pub(crate) provider_availability: Arc<ProviderAvailabilityUsecase>,
    pub availability_reader: Arc<dyn ProviderAvailabilityReader>,
    pub(crate) execution_tree_stops: Arc<DeferredProviderExecutionTreeStopTransaction>,
    pub(crate) execution_tree_registrations: Arc<DeferredStartedExecutionTreeRegistrar>,
}

pub(crate) struct DeferredStartedExecutionTreeRegistrar {
    target: std::sync::RwLock<
        Option<std::sync::Weak<crate::usecase::workflow::WorkflowRuntimeUsecase>>,
    >,
}

enum RegistrarError {
    Poisoned,
    Unavailable,
}

impl RegistrarError {
    fn workflow(self) -> crate::domain::workflow::WorkflowError {
        crate::domain::workflow::WorkflowError::technical(match self {
            Self::Poisoned => "execution tree registrar poisoned",
            Self::Unavailable => "execution tree runtime unavailable",
        })
    }
}

impl DeferredStartedExecutionTreeRegistrar {
    fn target(
        &self,
    ) -> Result<Arc<crate::usecase::workflow::WorkflowRuntimeUsecase>, RegistrarError> {
        self.target
            .read()
            .map_err(|_| RegistrarError::Poisoned)?
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .ok_or(RegistrarError::Unavailable)
    }

    fn new() -> Self {
        Self {
            target: std::sync::RwLock::new(None),
        }
    }

    pub(crate) fn bind(&self, target: Arc<crate::usecase::workflow::WorkflowRuntimeUsecase>) {
        *self
            .target
            .write()
            .expect("execution tree registrar poisoned") = Some(Arc::downgrade(&target));
    }
}

impl crate::usecase::agent_session::WorktreeMutationAdmission
    for DeferredStartedExecutionTreeRegistrar
{
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<
        crate::usecase::worktree_operation::WorktreeMutationGuard,
        crate::domain::workflow::WorkflowError,
    > {
        let target = self.target().map_err(|error| {
            crate::domain::workflow::WorkflowError::technical(match error {
                RegistrarError::Poisoned => "execution tree registrar lock poisoned",
                RegistrarError::Unavailable => "execution tree registrar unavailable",
            })
        })?;
        target.begin_worktree_mutation(path)
    }
}

#[async_trait::async_trait]
impl crate::usecase::agent_session::StartedExecutionTreeRegistrar
    for DeferredStartedExecutionTreeRegistrar
{
    async fn register_started_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<(), StartedExecutionTreeRegistrationError> {
        let target = self.target().map_err(|error| match error {
            RegistrarError::Poisoned => StartedExecutionTreeRegistrationError::Corrupt,
            RegistrarError::Unavailable => StartedExecutionTreeRegistrationError::Unavailable,
        })?;
        target.register_started_execution_tree(tree_id).await
    }
}

#[async_trait::async_trait]
impl crate::usecase::agent_session::AgentSessionExecutionTreeLifecycle
    for DeferredStartedExecutionTreeRegistrar
{
    async fn lock_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>, crate::domain::workflow::WorkflowError> {
        let target = self.target().map_err(RegistrarError::workflow)?;
        target.lock_execution_tree(tree_id).await
    }

    async fn restore_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let target = self.target().map_err(RegistrarError::workflow)?;
        target.restore_execution_tree_locked(tree_id).await
    }

    async fn resume_session(
        &self,
        tree_id: &str,
        session_id: &str,
    ) -> Result<
        crate::usecase::agent_session::SessionResumeOutcome,
        crate::domain::workflow::WorkflowError,
    > {
        let target = self.target().map_err(RegistrarError::workflow)?;
        crate::usecase::agent_session::AgentSessionExecutionTreeLifecycle::resume_session(
            target.as_ref(),
            tree_id,
            session_id,
        )
        .await
    }

    fn schedule_restart_after_abnormal_exit(
        &self,
        tree_id: &str,
        exit: crate::domain::agent_session::aggregates::AbnormalExitBeforeConversation,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let target = self.target().map_err(RegistrarError::workflow)?;
        target.schedule_restart_after_abnormal_exit(tree_id, exit)
    }
}

pub(crate) struct DeferredProviderExecutionTreeStopTransaction {
    target: std::sync::RwLock<Option<Arc<dyn ProviderExecutionTreeStopTransaction>>>,
}

impl DeferredProviderExecutionTreeStopTransaction {
    fn new() -> Self {
        Self {
            target: std::sync::RwLock::new(None),
        }
    }

    pub(crate) fn bind(&self, target: Arc<dyn ProviderExecutionTreeStopTransaction>) {
        *self
            .target
            .write()
            .expect("execution tree Stop router poisoned") = Some(target);
    }
}

#[async_trait::async_trait]
impl ProviderExecutionTreeStopTransaction for DeferredProviderExecutionTreeStopTransaction {
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<
        crate::usecase::worktree_operation::WorktreeMutationGuard,
        ProviderLifecycleIngressUsecaseError,
    > {
        let target = self
            .target
            .read()
            .map_err(|_| ProviderLifecycleIngressUsecaseError::Corrupt)?
            .clone()
            .ok_or(ProviderLifecycleIngressUsecaseError::StorageUnavailable)?;
        target.begin_worktree_mutation(path)
    }

    async fn commit_provider_stop(
        &self,
        command: ProviderExecutionTreeStopCommand,
        lifecycle_events: Vec<crate::domain::provider_lifecycle::ScopedProviderLifecycleEvent>,
    ) -> Result<
        crate::usecase::provider_lifecycle::ProviderStopCommit,
        ProviderLifecycleIngressUsecaseError,
    > {
        let target = self
            .target
            .read()
            .map_err(|_| ProviderLifecycleIngressUsecaseError::Corrupt)?
            .clone()
            .ok_or(ProviderLifecycleIngressUsecaseError::StorageUnavailable)?;
        target.commit_provider_stop(command, lifecycle_events).await
    }
}

pub fn compose_agent_sessions(
    input: AgentSessionCompositionInput,
) -> Result<AgentSessionComposition, ProviderAvailabilityUsecaseError> {
    let repository: Arc<dyn crate::domain::local_event::LocalEventTransactionRepository> =
        input.execution_reads.store.clone();
    let installation_id = input.execution_reads.store.installation_id().to_string();
    let provider_lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(LocalProviderLifecycleEventRepository::new(
            input.retrying.clone(),
            repository.clone(),
            installation_id.clone(),
        )),
    ));
    let session_repository = Arc::new(LocalAgentSessionRepository::new(
        input.execution_reads.store.clone(),
    ));
    let sessions = Arc::new(AgentSessionUsecase::new(
        session_repository.clone(),
        Arc::new(crate::adaptor::gateway::comment::ThreadRepositoryImpl::new(
            input.data_dir.clone(),
        )),
        crate::domain::agent_session::services::AgentSessionService::new(
            input.terminal.clone(),
            input.terminal.clone(),
        ),
        input.session_tabs.clone(),
    ));
    let mut hook_health = ProviderHookHealthUsecase::new(Arc::new(
        LocalProviderHookHealthRepository::new(repository, installation_id),
    ));
    if let Some(publisher) = input.state_publisher.clone() {
        hook_health = hook_health.with_state_publisher(publisher);
    }
    let hook_health = Arc::new(hook_health);
    let hook_health_read = Arc::new(ProviderHookHealthReadUsecase::new(
        hook_health.clone(),
        Arc::new(LocalProviderHookHealthFailureQuery::new(
            input.data_dir.clone(),
        )),
    ));
    let execution_tree_stops = Arc::new(DeferredProviderExecutionTreeStopTransaction::new());
    let execution_tree_registrations = Arc::new(DeferredStartedExecutionTreeRegistrar::new());
    let usage_model = Arc::new(
        crate::adaptor::gateway::agent_session::provider_usage::ProviderUsageReadModel::default(),
    );
    let usage = Arc::new(crate::usecase::provider_usage::ProviderUsageUsecase::new(
        Arc::new(
            crate::adaptor::gateway::agent_session::provider_usage::LocalProviderUsageSource {
                claude_account: dirs::home_dir()
                    .map(|home| home.join(".claude.json"))
                    .unwrap_or_else(|| {
                        input
                            .data_dir
                            .join("provider-history-unavailable/.claude.json")
                    }),
                codex_home: input.codex_home.clone(),
            },
        ),
        usage_model.clone(),
        usage_model,
        Arc::new(crate::adaptor::gateway::agent_session::provider_usage::CodexUsageObservationStore::default()),
        Arc::new(crate::adaptor::gateway::agent_session::provider_usage::SystemProviderUsageClock),
        input.subscriptions.clone(),
    ));
    let lifecycle_ingress = Arc::new(
        ProviderLifecycleIngressUsecase::new(
            std::sync::Arc::new(
                crate::adaptor::gateway::provider_lifecycle::LocalProviderPayloadInterpreter,
            ),
            std::sync::Arc::new(crate::adaptor::gateway::identity::RandomIdentityIssuer),
            provider_lifecycle.clone(),
            sessions.clone(),
            hook_health.clone(),
            (session_repository.clone(), execution_tree_stops.clone()),
            input.subscriptions.clone(),
        )
        .with_program_statuses(input.terminal.clone())
        .with_subagent_transcripts(Arc::new(
            crate::adaptor::gateway::provider_lifecycle::LocalSubagentTranscriptReader::new(
                input.codex_home.clone(),
            ),
        ))
        .with_usage(usage.clone()),
    );
    let launch_gateway = Arc::new(LocalProviderAgentLaunchGateway::new(
        input.data_dir,
        input.cli_binary,
        input.hook_token,
        input.claude_config_dir.clone(),
        input.git,
    ));
    let mut provider_availability = ProviderAvailabilityUsecase::initialize(
        input.provider_executable_config,
        input.provider_executable_probe,
        input.config_mutation,
    )?;
    if let Some(publisher) = input.state_publisher {
        provider_availability = provider_availability.with_state_publisher(publisher);
    }
    let provider_availability = Arc::new(provider_availability);
    let availability_reader: Arc<dyn ProviderAvailabilityReader> = provider_availability.clone();
    let history_gateway = Arc::new(LocalAgentSessionHistoryGateway::new(
        input.claude_config_dir,
        input.codex_home,
    ));
    let history_read = Arc::new(AgentSessionHistoryReadUsecase::new(Arc::new(
        LocalAgentSessionHistoryQueryService::new(
            history_gateway.clone(),
            session_repository.clone(),
        ),
    )));
    let provider_session_title_ingestion = Arc::new(ProviderSessionTitleIngestionUsecase::new(
        session_repository.clone(),
        history_gateway.clone(),
        input.subscriptions.clone(),
    ));
    let rename = Arc::new(AgentSessionRenameUsecase::new(
        session_repository,
        input.subscriptions.clone(),
    ));
    let provider_runtime = ProviderAgentRuntime::new(
        availability_reader.clone(),
        launch_gateway.clone(),
        input.terminal.clone(),
    );
    let workspace_trees =
        crate::adaptor::gateway::workspace_tree::SqliteWorkspaceTreeRepository::with_reads(
            input.execution_reads.clone(),
            input.failures.clone(),
        );
    let launch = Arc::new(AgentSessionLaunchUsecase::new(
        std::sync::Arc::new(crate::adaptor::gateway::telemetry::TelemetryGateway),
        sessions.clone(),
        provider_lifecycle.clone(),
        provider_runtime.clone(),
        history_gateway,
        hook_health.clone(),
        execution_tree_registrations.clone(),
        input.launch_retention,
        workspace_trees.clone(),
        input.session_tabs,
        Arc::new(crate::adaptor::gateway::workflow::RepositoryIsolatedWorktreeGateway),
    ));
    let lifecycle = Arc::new(AgentSessionLifecycleUsecase::new(
        std::sync::Arc::new(crate::adaptor::gateway::identity::RandomIdentityIssuer),
        sessions.clone(),
        provider_lifecycle.clone(),
        provider_runtime,
        hook_health.clone(),
        input.subscriptions.clone(),
        execution_tree_registrations.clone(),
        workspace_trees.clone(),
        Arc::new(crate::adaptor::gateway::workflow::RepositoryIsolatedWorktreeGateway),
    ));
    let query: Arc<dyn AgentSessionQueryService> = Arc::new(LocalAgentSessionQueryService::new(
        input.execution_reads.store.clone(),
    ));
    let read = Arc::new(AgentSessionReadUsecase::new(
        std::sync::Arc::new(crate::adaptor::gateway::identity::RandomIdentityIssuer),
        query,
        lifecycle.clone(),
    ));
    let initial_instruction = Arc::new(AgentSessionInitialInstructionUsecase::new(
        sessions.clone(),
        input.terminal.clone(),
    ));
    let program_status = Arc::new(
        crate::usecase::provider_lifecycle::ProviderProgramStatusUsecase::new(
            input.terminal.clone(),
            lifecycle_ingress.clone(),
            input.retrying.limiter.clone(),
        ),
    );
    let exit = Arc::new(AgentSessionExitUsecase::new(
        input.terminal,
        lifecycle.clone(),
    ));

    Ok(AgentSessionComposition {
        usage,
        provider_lifecycle,
        sessions,
        history_read,
        provider_session_title_ingestion,
        rename,
        hook_health_read,
        lifecycle_ingress,
        launch,
        initial_instruction,
        lifecycle,
        program_status,
        exit,
        read,
        provider_availability,
        availability_reader,
        execution_tree_stops,
        execution_tree_registrations,
    })
}

#[cfg(test)]
#[path = "agent_session_wiring_test.rs"]
mod agent_session_wiring_tests;
