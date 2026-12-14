//! repository / usecase builder 群の composition root（DI 配線）。
//!
//! gateway 実装を repository / usecase へ合成する組み立ては controller の責務であり、
//! gateway 層や各エントリポイントへ漏らさない（依存方向の遵守）。AppState を持つ
//! ClientService の入口だけでなく、MCP・watcher・workflow など非 AppState
//! エントリも、ここで構築した usecase を各 State へ注入する形で受け取る。
//!
//! repository / code / agent_session / workflow などの usecase builder を一元的に束ね、
//! query service や gateway 協力者は対応する usecase の構築時に注入する。

use crate::adaptor::gateway::workflow::{
    definition_repository::WorkflowDefinitionFileRepository,
    diagnostics_gateway::WorkflowDiagnosticsFileGateway,
    execution_projection_repository::WorkflowExecutionProjectionLogRepository,
    facet_repository::WorkflowFacetFileRepository,
    summary_query::{FacetFileQueryService, WorkflowDefinitionFileQueryService},
};
use crate::adaptor::gateway::workspace_tree::execution_reads::ExecutionReads;
use std::sync::Arc;

use crate::adaptor::gateway::code::branch_base::BranchBaseResolverGateway;
use crate::adaptor::gateway::code::diff_compute::DiffComputerGateway;
use crate::adaptor::gateway::code::file_content::FileContentGateway;
use crate::adaptor::gateway::code::staging::StagingGateway;
use crate::adaptor::gateway::comment::{
    FileReviewEventStore, SystemReviewClock, UuidReviewIdGenerator,
};
use crate::adaptor::gateway::git_host::{GitHubGitHostGateway, InMemoryTtlCache, LatestPrStatuses};
#[cfg(any(test, feature = "test-support"))]
use crate::adaptor::gateway::local_event_store::LocalEventStore;
#[cfg(any(test, feature = "test-support"))]
use crate::adaptor::gateway::local_event_store::LocalEventStoreConfig;
use crate::adaptor::gateway::repository::git::GitGateway;
use crate::adaptor::gateway::repository::util::RepoLocatorGateway;
#[cfg(any(test, feature = "test-support"))]
use crate::adaptor::gateway::repository::worktree_terminal::NoopWorktreeTerminalGateway;
#[cfg(any(test, feature = "test-support"))]
use crate::adaptor::gateway::terminal_surface::runtime_gateway_impl::TerminalSurfaceRuntimeGateway;
#[cfg(any(test, feature = "test-support"))]
use crate::adaptor::gateway::workflow::PassthroughManagedWorktreeGateway;
use crate::adaptor::gateway::workflow::{
    ExecutionTreeArchiveFactRepository, RepositoryManagedWorktreeGateway,
    WorkflowRuntimeCommandGateway, WorkflowRuntimeCommandGatewayDeps,
};
use crate::domain::app_config::{AppConfigRepository, RepositoryConfigRepository};
use crate::domain::git::WorktreeTerminalGateway;
use crate::domain::git_host::{CacheTtl, IssueInfo};
use crate::domain::workflow::ManagedWorktreeService;
use crate::usecase::code_query_service::CodeQueryService;
use crate::usecase::code_usecase::CodeUsecase;
use crate::usecase::comment::{
    ReviewClock, ReviewCommentUsecase, ReviewEventStore, ReviewIdGenerator,
};
use crate::usecase::git_host::GitHostUsecase;
use crate::usecase::git_usecase::GitUsecase;
#[cfg(any(test, feature = "test-support"))]
use crate::usecase::terminal_surface::application::TerminalSurfaceApplication;
use crate::usecase::workflow::{
    WorkflowRuntimeUsecase, WorkflowUsecase, WorkspaceNodeActionResolver,
    WorkspaceNodeCommandUsecase,
};

/// git ベースの repository usecase を既定の gateway 実装で構築する。
/// terminal runtime を持たない composition（standalone read-only・テスト）向けに、
/// worktree terminal 停止は no-op とする。
#[cfg(any(test, feature = "test-support"))]
pub fn build_repository_usecase() -> GitUsecase {
    build_repository_usecase_with_worktree_terminals(
        Arc::new(NoopWorktreeTerminalGateway),
        Arc::new(crate::adaptor::gateway::app_config::AppConfig::new(
            Default::default(),
            std::path::PathBuf::new(),
        )),
        Default::default(),
    )
}

/// worktree 削除時に紐づく terminal surface を停止できる repository usecase を構築する
/// （daemon の composition 用）。
pub(crate) fn build_repository_usecase_with_worktree_terminals(
    worktree_terminals: Arc<dyn WorktreeTerminalGateway>,
    repository_config: Arc<dyn RepositoryConfigRepository>,
    operations: Arc<crate::usecase::worktree_operation::WorktreeOperations>,
) -> GitUsecase {
    GitUsecase::new(
        Arc::new(GitGateway::new(repository_config)),
        Arc::new(RepoLocatorGateway),
        worktree_terminals,
        operations,
    )
}

pub fn build_git_host_usecase() -> GitHostUsecase {
    let ttl = CacheTtl::EXTERNAL_INFORMATION;
    GitHostUsecase::new(
        Arc::new(GitHubGitHostGateway::default()),
        Arc::new(LatestPrStatuses::default()),
        Arc::new(InMemoryTtlCache::<Vec<IssueInfo>>::new(ttl)),
    )
}

/// code usecase を既定の gateway 実装で構築する。
/// staging（書き込み）は Command 側 Usecase が、ファイル内容参照・diff バッファ計算・
/// branch diff（読み取り）は `CodeQueryService` が各 gateway へ委譲する。
/// repository の設定の読み取り先をベースブランチの参照に渡す。
pub(crate) fn build_code_usecase_with_gateways(
    repository_config: Arc<dyn RepositoryConfigRepository>,
) -> CodeUsecase {
    let query = CodeQueryService::new(
        Arc::new(FileContentGateway),
        Arc::new(DiffComputerGateway),
        Arc::new(BranchBaseResolverGateway::new(Arc::new(GitGateway::new(
            repository_config,
        )))),
    );
    CodeUsecase::new(
        Arc::new(StagingGateway),
        query,
        Arc::new(crate::adaptor::gateway::code::directory::DirectoryQueryGateway),
        Arc::new(crate::adaptor::gateway::code::directory::DirectoryQueryGateway),
    )
}

#[cfg(any(test, feature = "test-support"))]
pub fn build_code_usecase() -> CodeUsecase {
    build_code_usecase_with_gateways(Arc::new(
        crate::adaptor::gateway::app_config::AppConfig::new(
            Default::default(),
            std::path::PathBuf::new(),
        ),
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub fn build_terminal_surface_application_for_tests() -> TerminalSurfaceApplication {
    let hub =
        Arc::new(crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub::new());
    TerminalSurfaceApplication::new(
        std::sync::Arc::new(crate::adaptor::gateway::telemetry::TelemetryGateway),
        Arc::new(TerminalSurfaceRuntimeGateway::default()),
        Arc::new(crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender())),
        hub,
        crate::test_support::terminal_config(""),
    )
}

pub fn build_review_comment_usecase() -> ReviewCommentUsecase {
    let store: Arc<dyn ReviewEventStore> = Arc::new(FileReviewEventStore::default());
    let clock: Arc<dyn ReviewClock> = Arc::new(SystemReviewClock);
    let id_generator: Arc<dyn ReviewIdGenerator> = Arc::new(UuidReviewIdGenerator);
    ReviewCommentUsecase::new(store, clock, id_generator)
}

pub fn build_workspace_list_usecase(
    repositories: Arc<crate::usecase::repo_paths_usecase::RepoPathsUsecase>,
    repository: Arc<GitUsecase>,
    repository_state: Arc<crate::usecase::repository_state::RepositoryStateService>,
    workflow: Arc<WorkflowUsecase>,
    git_host: Arc<GitHostUsecase>,
) -> crate::usecase::workspace_tree::WorkspaceListUsecase {
    crate::usecase::workspace_tree::WorkspaceListUsecase::new(
        repositories,
        repository,
        repository_state,
        workflow,
        git_host,
    )
}

pub(crate) fn build_workspace_node_command_usecase(
    resolver: Arc<dyn WorkspaceNodeActionResolver>,
    workflows: Arc<dyn crate::usecase::workflow::WorkspaceNodeWorkflowCommandExecutor>,
    session_renames: Arc<dyn crate::usecase::agent_session::AgentSessionRenameExecutor>,
) -> WorkspaceNodeCommandUsecase {
    WorkspaceNodeCommandUsecase::new(resolver, workflows, session_renames)
}

/// Test helper using the same mandatory canonical store wiring as production.
#[cfg(any(test, feature = "test-support"))]
pub fn build_workflow_usecase(
    data_dir: impl Into<std::path::PathBuf>,
    workflows_dir: Option<std::path::PathBuf>,
) -> WorkflowUsecase {
    build_workflow_usecase_and_store(data_dir, workflows_dir).0
}

/// Test composition hook that exposes the single writer owned by the workflow
/// services. Integration tests that exercise canonical runtime commits must
/// reuse this writer instead of opening a competing writer for the same DB.
#[cfg(any(test, feature = "test-support"))]
pub fn build_workflow_usecase_and_store(
    data_dir: impl Into<std::path::PathBuf>,
    workflows_dir: Option<std::path::PathBuf>,
) -> (WorkflowUsecase, Arc<LocalEventStore>) {
    let data_dir = data_dir.into();
    let local_event_store = LocalEventStore::open(LocalEventStoreConfig::production(
        data_dir.clone(),
        std::sync::Arc::new(crate::common::retry::RetryLimiter::new()),
    ))
    .expect("test workflow composition requires the canonical local event store");
    let workflow_usecase = build_workflow_services_with_gateways(
        Arc::new(crate::adaptor::gateway::failure_records::FailureRecordStore::default()),
        Arc::new(PassthroughManagedWorktreeGateway),
        Arc::new(crate::usecase::workflow::test_support::NoopEditorSettingsGateway),
        Arc::new(crate::usecase::workflow::test_support::NoopEditorLauncherGateway),
        ExecutionReads::new(local_event_store.clone()),
        None,
        workflows_dir,
    );
    (workflow_usecase, local_event_store)
}

pub struct WorkflowEditorDependencies {
    pub settings: Arc<dyn crate::domain::external_editor::EditorSettingsGateway>,
    pub launcher: Arc<dyn crate::domain::external_editor::EditorLauncherGateway>,
    pub workflows_dir: std::path::PathBuf,
}

pub fn build_workflow_services_with_repository_worktrees(
    failures: Arc<crate::adaptor::gateway::failure_records::FailureRecordStore>,
    git_usecase: Arc<GitUsecase>,
    app_config: Arc<dyn AppConfigRepository>,
    execution_reads: Arc<ExecutionReads>,
    processes: Arc<dyn crate::domain::workflow::NodeProcessReader>,
    editor: WorkflowEditorDependencies,
) -> WorkflowUsecase {
    build_workflow_services_with_gateways(
        failures,
        Arc::new(RepositoryManagedWorktreeGateway::new(
            git_usecase,
            app_config.clone(),
        )),
        editor.settings,
        editor.launcher,
        execution_reads,
        Some(processes),
        Some(editor.workflows_dir),
    )
}

/// gateway を呼び出し側から差し替えられる workflow composition。production 配線と
/// acceptance harness の双方がこの一箇所を通る。
#[allow(clippy::too_many_arguments)]
pub fn build_workflow_services_with_gateways(
    failures: Arc<crate::adaptor::gateway::failure_records::FailureRecordStore>,
    worktrees: Arc<dyn ManagedWorktreeService>,
    editor_settings: Arc<dyn crate::domain::external_editor::EditorSettingsGateway>,
    editor_launcher: Arc<dyn crate::domain::external_editor::EditorLauncherGateway>,
    execution_reads: Arc<ExecutionReads>,
    processes: Option<Arc<dyn crate::domain::workflow::NodeProcessReader>>,
    workflows_dir: Option<std::path::PathBuf>,
) -> WorkflowUsecase {
    let store = execution_reads.store.clone();
    let workflows_dir =
        workflows_dir.unwrap_or_else(WorkflowDefinitionFileRepository::default_workflows_dir);
    let facets_base_dir =
        crate::adaptor::gateway::workflow::facet::resolve_facets_base_dir(&workflows_dir);
    let execution_archives = Arc::new(ExecutionTreeArchiveFactRepository::new(store.clone()));
    let mut workspace_nodes =
        crate::adaptor::gateway::workspace_tree::SqliteWorkspaceTreeRepository::with_reads(
            execution_reads.clone(),
            failures.clone(),
        );
    Arc::get_mut(&mut workspace_nodes)
        .expect("new workspace repository")
        .processes = processes.clone();
    let mut workspace_query =
        crate::adaptor::gateway::workspace_tree::SqliteWorkspaceQueryService::with_reads(
            execution_reads.clone(),
            failures.clone(),
        );
    Arc::get_mut(&mut workspace_query)
        .expect("new workspace query service")
        .processes = processes.clone();
    let definitions = Arc::new(WorkflowDefinitionFileRepository::new(
        workflows_dir.clone(),
        facets_base_dir.clone(),
    ));
    let facets = Arc::new(WorkflowFacetFileRepository::new(facets_base_dir.clone()));
    let execution_projection =
        Arc::new(WorkflowExecutionProjectionLogRepository::new(store.clone()));
    let trees = Arc::new(
        crate::adaptor::gateway::workflow::runtime_command_gateway::ExecutionTreeFactRepository::new(
            Some(store.clone()),
        ),
    );
    let diagnostics = Arc::new(WorkflowDiagnosticsFileGateway::new(
        workflows_dir.clone(),
        facets_base_dir.clone(),
    ));
    WorkflowUsecase::new(
        trees,
        processes,
        Arc::new(WorkflowDefinitionFileQueryService::new(
            workflows_dir.clone(),
            facets_base_dir.clone(),
        )),
        Arc::new(FacetFileQueryService::new(facets_base_dir.clone())),
        definitions,
        facets,
        worktrees.clone(),
        editor_settings,
        editor_launcher,
        Arc::new(
            crate::adaptor::gateway::workflow::directory_service::WorkflowDirectoryFileService::new(
                workflows_dir,
            ),
        ),
        diagnostics,
        execution_archives.clone(),
        workspace_nodes,
        workspace_query,
        execution_projection,
    )
}

pub fn build_workflow_runtime_usecase(
    retrying: Arc<crate::usecase::retry::Retrying>,
    app: crate::adaptor::gateway::workflow::workflow_host::WorkflowRuntimeDependencies,
    deps: WorkflowRuntimeCommandGatewayDeps,
    daemon: Arc<crate::adaptor::gateway::daemon::InMemoryDaemonRepository>,
    workflows_dir: std::path::PathBuf,
) -> Result<
    (
        WorkflowRuntimeUsecase,
        Option<Arc<crate::usecase::workflow::startup::WorkflowStartupUsecase>>,
    ),
    crate::domain::workflow::WorkflowError,
> {
    let worktrees = Arc::new(
        crate::adaptor::gateway::workflow::runtime_resolver::AppConfigManagedWorktreeResolver::new(
            deps.git_usecase.clone(),
            deps.app_config.clone(),
        ),
    );
    build_workflow_runtime_with_worktrees(retrying, app, deps, daemon, workflows_dir, worktrees)
}

pub(crate) fn build_workflow_runtime_with_worktrees(
    retrying: Arc<crate::usecase::retry::Retrying>,
    app: crate::adaptor::gateway::workflow::workflow_host::WorkflowRuntimeDependencies,
    deps: WorkflowRuntimeCommandGatewayDeps,
    daemon: Arc<crate::adaptor::gateway::daemon::InMemoryDaemonRepository>,
    workflows_dir: std::path::PathBuf,
    worktrees: Arc<dyn ManagedWorktreeService>,
) -> Result<
    (
        WorkflowRuntimeUsecase,
        Option<Arc<crate::usecase::workflow::startup::WorkflowStartupUsecase>>,
    ),
    crate::domain::workflow::WorkflowError,
> {
    use crate::adaptor::gateway::workflow::{
        runtime_command_gateway::{NodeDefinitionIds, NodeExecutionIds},
        startup_repository::StoredWorkflowStartupRepository,
    };
    use crate::usecase::workflow::execution_progress::{
        ExecutionProgressDependencies, ExecutionProgressUsecase,
    };
    use crate::usecase::workflow::startup::WorkflowStartupUsecase;
    let operations = deps.git_usecase.worktree_operations();
    let facets_base_dir =
        crate::adaptor::gateway::workflow::facet::resolve_facets_base_dir(&workflows_dir);
    let facets = Arc::new(WorkflowFacetFileRepository::new(facets_base_dir.clone()));
    let definitions = Arc::new(WorkflowDefinitionFileRepository::new(
        workflows_dir,
        facets_base_dir,
    ));
    let store = app.store.clone().ok_or_else(|| {
        crate::domain::workflow::WorkflowError::technical("fact store unavailable")
    })?;
    let archives = Arc::new(ExecutionTreeArchiveFactRepository::from_backend(
        crate::adaptor::gateway::workflow::fact_log::FactLogReadBackend::Live(store.clone()),
    ));
    let runtime = Arc::new(WorkflowRuntimeCommandGateway::new(
        app.clone(),
        retrying.clone(),
    ));
    let progress = ExecutionProgressUsecase::new(ExecutionProgressDependencies {
        retrying: retrying.clone(),
        trees: Arc::new(
            crate::adaptor::gateway::workflow::runtime_command_gateway::ExecutionTreeFactRepository::new(
                app.store.clone(),
            ),
        ),
        sessions: Arc::new(crate::usecase::agent_session::WorkflowNodeSessions::new(
            deps.agent_session_launch,
            deps.agent_session_initial_instruction,
            deps.agent_session_lifecycle,
            Arc::new(crate::adaptor::gateway::identity::RandomIdentityIssuer),
        )),
        commands: deps.node_processes.clone(),
        processes: deps.node_processes,
        isolated_worktrees: deps.isolated_worktrees,
        facets: facets.clone(),
        clock: runtime.clone(),
        secrets: runtime.clone(),
        node_execution_ids: Arc::new(NodeExecutionIds),
        definition_ids: Arc::new(NodeDefinitionIds),
        provider_events: runtime,
        daemon,
        state_changes: app.state_changes.clone(),
    });
    let startup = Arc::new(WorkflowStartupUsecase::new(
        Arc::new(StoredWorkflowStartupRepository(store)),
        progress.clone(),
    ));
    Ok((
        WorkflowRuntimeUsecase::new_with_worktree_operations(
            retrying,
            progress,
            deps.app_config,
            archives,
            operations,
            deps.session_tabs,
            deps.provider_availability,
            facets,
            definitions,
            worktrees,
        )
        .with_state_publisher(app.state_changes),
        Some(startup),
    ))
}

/// Runs issue #1372 maintenance only after the fixed SQLite authority is
/// admitted. Inventory collection and sweeping are both blocking filesystem
/// work, while canonical runtime-protection is read asynchronously from the
/// already-open SQLite repository.
///
/// The GC inventory intentionally has no Session/Workflow file-store input.
/// Active Session and running Workflow protection comes from the canonical
/// the bounded `CanonicalRuntimeOwnerSnapshot`, so workspace-state/review
/// retention remains functional without violating issue #1499 B-070 or
/// composing independently snapshotted pages.
pub(crate) fn spawn_startup_app_data_gc(
    composition: crate::adaptor::controller::app_data_composition::ProductionAppDataComposition,
    shared_repo_paths: crate::adaptor::gateway::repository::repo_paths::SharedRepoPaths,
    repository: Arc<dyn crate::domain::local_event::LocalEventTransactionRepository>,
    execution_trees: Arc<dyn crate::usecase::app_data_gc::ExecutionTreeGc>,
    workspace_states: Arc<dyn crate::domain::workspace_state::WorkspaceStateRepository>,
) {
    tokio::spawn(async move {
        composition
            .run_startup_gc_pass(
                shared_repo_paths,
                repository,
                execution_trees,
                workspace_states,
            )
            .await;
    });
}

pub fn build_pull_request_usecase(
    config: Arc<dyn RepositoryConfigRepository>,
    git_host: Arc<GitHostUsecase>,
) -> crate::usecase::git_host::PullRequestUsecase {
    build_pull_request_usecase_with_provider(
        config,
        git_host,
        Arc::new(GitHubGitHostGateway::default()),
    )
}

pub fn build_pull_request_usecase_with_provider(
    config: Arc<dyn RepositoryConfigRepository>,
    git_host: Arc<GitHostUsecase>,
    provider: Arc<dyn crate::domain::git_host::GitHostProvider>,
) -> crate::usecase::git_host::PullRequestUsecase {
    crate::usecase::git_host::PullRequestUsecase::new(
        Arc::new(GitGateway::new(config)),
        git_host,
        provider,
        Arc::new(crate::adaptor::gateway::git_host::cache::LatestPullRequests::default()),
    )
}
