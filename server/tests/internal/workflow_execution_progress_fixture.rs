use releashd::test_support::integration::{daemon, platform, workflow, workspace};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct ProgressFixture {
    pub(crate) control_plane: workflow::WorkflowControlPlaneUsecase,
    pub(crate) progress: workflow::ExecutionProgressUsecase,
    pub(crate) runtime: workflow::WorkflowRuntimeUsecase,
    pub(crate) definitions: Arc<workflow::FakeDefinitionRepository>,
    pub(crate) node_processes: Arc<workflow::WorkflowNodeProcesses>,
    pub(crate) managed: Arc<dyn workflow::ManagedWorktreeService>,
    pub(crate) isolated: Arc<dyn workflow::IsolatedWorktreeService>,
    pub(crate) trees: Arc<workspace::SqliteWorkspaceTreeRepository>,
    pub(crate) workspace_states: Arc<workspace::MemoryWorkspaceStateRepository>,
    pub(crate) daemon: Arc<daemon::InMemoryDaemonRepository>,
}

impl ProgressFixture {
    pub(crate) fn new(
        directory: &std::path::Path,
        app: workflow::WorkflowRuntimeDependencies,
        sessions: Arc<dyn workflow::NodeSessionService>,
        worktrees: Arc<dyn workflow::IsolatedWorktreeService>,
        managed: Arc<dyn workflow::ManagedWorktreeService>,
        node_processes: Arc<workflow::WorkflowNodeProcesses>,
    ) -> Self {
        let store = app.store.clone().unwrap();
        let retrying = platform::shared().clone();
        let gateway = Arc::new(workflow::WorkflowRuntimeCommandGateway::new(
            app.clone(),
            retrying.clone(),
        ));
        let facets = Arc::new(workflow::WorkflowFacetFileRepository);
        let definitions = Arc::new(workflow::FakeDefinitionRepository::default());
        let daemon = daemon::serving();
        let progress =
            workflow::ExecutionProgressUsecase::new(workflow::ExecutionProgressDependencies {
                origins: workflow::DefinitionOrigins::new(
                    workflow::WorkflowDirectory::new(directory.join("workflows")),
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../workflows"),
                ),
                retrying,
                trees: Arc::new(workflow::ExecutionTreeFactRepository::new(Some(
                    store.clone(),
                ))),
                sessions,
                commands: node_processes.clone(),
                processes: node_processes.clone(),
                isolated_worktrees: worktrees.clone(),
                facets: facets.clone(),
                clock: gateway.clone(),
                secrets: gateway.clone(),
                node_execution_ids: Arc::new(workflow::NodeExecutionIds),
                definition_ids: Arc::new(workflow::NodeDefinitionIds),
                provider_events: gateway,
                daemon: daemon.clone(),
                state_changes: app.state_changes.clone(),
            });
        let trees = workspace::SqliteWorkspaceTreeRepository::new(
            store.clone(),
            Arc::new(platform::FailureRecordStore::default()),
        );
        let workspace_states = Arc::new(workspace::MemoryWorkspaceStateRepository::default());
        let tabs = workspace::SessionTabsUsecase::new(
            workspace_states.clone(),
            trees.clone(),
            app.state_changes,
        );
        let runtime = workflow::runtime_for_progress(
            progress.clone(),
            tabs,
            Arc::new(workflow::ExecutionTreeArchiveFactRepository::new(store)),
            facets,
            definitions.clone(),
            managed.clone(),
        );
        let control_plane = workflow::WorkflowControlPlaneUsecase::new(
            platform::shared().clone(),
            progress.clone(),
            Arc::new(
                releashd::test_support::integration::settings::AppConfig::new(
                    Default::default(),
                    directory.join("config.toml"),
                ),
            ),
        );
        Self {
            control_plane,
            progress,
            runtime,
            definitions,
            node_processes,
            daemon,
            trees,
            workspace_states,
            managed,
            isolated: worktrees,
        }
    }

    pub(crate) async fn start(
        &self,
        workflow: workflow::WorkflowDefinitionContent,
        root: &str,
        request: Option<String>,
    ) -> Result<String, workflow::WorkflowError> {
        let name = workflow.name.clone();
        workflow::register_test_workflow(&self.definitions, workflow);
        self.runtime
            .start_execution(workflow::StartExecutionCommand {
                workflow_name: name,
                worktree_path: root.into(),
                request,
            })
            .await
    }
}
