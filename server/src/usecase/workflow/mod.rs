//! Workflow command usecases.
//!
//! This layer orchestrates domain aggregates through repository/gateway ports.
//! Controllers, CLI adapters, and watchers should converge
//! here as the legacy `workflow` module is removed.

pub(crate) mod command;
pub(crate) mod control_plane;
mod definition;
pub(crate) mod execution_archive;
pub(crate) mod execution_progress;
pub(crate) mod facet;
mod node_session;
pub(crate) mod node_startup;
pub(crate) mod output;
pub(crate) mod runtime_command;
pub(crate) mod startup;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_support;
mod workspace_node_command;
pub(crate) mod workspace_tree;

pub mod diagnostic_dto;
pub mod diagnostics_query;
pub mod summary_query;
pub use diagnostics_query::{WorkflowDiagnosticsQueryService, WorkflowDiagnosticsTarget};
pub use summary_query::{
    FacetQueryService, FacetSummaryDto, WorkflowDefinitionQueryService, WorkflowSummaryDto,
};

use crate::domain::external_editor::{EditorLauncherGateway, EditorSettingsGateway};
use crate::domain::workflow::{
    ExecutionStatusFilter, ExecutionTree, ExecutionTreeArchiveRepository, ExecutionTreeId,
    ExecutionTreeRepository, FacetKind, FacetRepository, ManagedWorktreeService, NodeProcessReader,
    WorkflowDefinition, WorkflowDefinitionName, WorkflowDefinitionRepository,
    WorkflowDirectoryService, WorkflowError,
};

use definition::WorkflowDefinitionUsecase;
use facet::WorkflowFacetUsecase;
pub use node_session::NodeSessionService;
pub(crate) use output::WorkflowOutputUsecase;
pub use runtime_command::WorkflowRuntimeUsecase;
pub(crate) use workspace_node_command::{
    ApproveWorkspaceNodeCommand, RenameWorkspaceSessionNodeCommand, RetryWorkspaceNodeCommand,
    WorkspaceNodeActionResolver, WorkspaceNodeCommandUsecase, WorkspaceNodeWorkflowCommandExecutor,
};
pub(crate) use workspace_tree::{
    NodeWorktreeDto, WorkspaceCommandNodeContentDto, WorkspaceCommandResultDto,
    WorkspaceNodeAttemptDto, WorkspaceNodeCapabilitiesDto, WorkspaceNodeContentDto,
    WorkspaceNodeDetailDto, WorkspaceSessionNodeContentDto,
};

/// 定義と Facet の操作、および workflow の読み取りの入口。
#[derive(Clone)]
pub struct WorkflowUsecase {
    definitions: std::sync::Arc<dyn WorkflowDefinitionRepository>,
    trees: std::sync::Arc<dyn ExecutionTreeRepository>,
    processes: Option<std::sync::Arc<dyn NodeProcessReader>>,
    definition_commands: WorkflowDefinitionUsecase,
    facet_commands: WorkflowFacetUsecase,
    output: WorkflowOutputUsecase,
    worktrees: std::sync::Arc<dyn ManagedWorktreeService>,
    execution_archives: std::sync::Arc<dyn ExecutionTreeArchiveRepository>,
    workspace_nodes: std::sync::Arc<dyn crate::domain::workspace_tree::WorkspaceTreeRepository>,
    workspace_query: std::sync::Arc<dyn crate::usecase::workspace_tree::WorkspaceQueryService>,
    /// 一覧に出す worktree ごとの、最後に読めた実行木と直近の失敗。
    retained_trees: std::sync::Arc<
        parking_lot::Mutex<
            std::collections::HashMap<
                String,
                crate::usecase::fetched::Fetched<crate::domain::workspace_tree::WorkspaceTree>,
            >,
        >,
    >,
    diagnostics: std::sync::Arc<dyn WorkflowDiagnosticsQueryService>,
    definition_query: std::sync::Arc<dyn WorkflowDefinitionQueryService>,
    facet_query: std::sync::Arc<dyn FacetQueryService>,
}

impl WorkflowUsecase {
    /// 操作と読み取りに使う依存先を受け取る。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        trees: std::sync::Arc<dyn ExecutionTreeRepository>,
        processes: Option<std::sync::Arc<dyn NodeProcessReader>>,
        definition_query: std::sync::Arc<dyn WorkflowDefinitionQueryService>,
        facet_query: std::sync::Arc<dyn FacetQueryService>,
        definitions: std::sync::Arc<dyn WorkflowDefinitionRepository>,
        facets: std::sync::Arc<dyn FacetRepository>,
        worktrees: std::sync::Arc<dyn ManagedWorktreeService>,
        editor_settings: std::sync::Arc<dyn EditorSettingsGateway>,
        editor_launcher: std::sync::Arc<dyn EditorLauncherGateway>,
        directory_service: std::sync::Arc<dyn WorkflowDirectoryService>,
        diagnostics: std::sync::Arc<dyn WorkflowDiagnosticsQueryService>,
        execution_archives: std::sync::Arc<dyn ExecutionTreeArchiveRepository>,
        workspace_nodes: std::sync::Arc<dyn crate::domain::workspace_tree::WorkspaceTreeRepository>,
        workspace_query: std::sync::Arc<dyn crate::usecase::workspace_tree::WorkspaceQueryService>,
        node_artifacts: std::sync::Arc<dyn crate::domain::workflow::NodeArtifactRepository>,
    ) -> Self {
        let definition_commands = WorkflowDefinitionUsecase::new(
            definitions.clone(),
            editor_settings.clone(),
            editor_launcher.clone(),
            directory_service,
        );
        let facet_commands =
            WorkflowFacetUsecase::new(facets.clone(), editor_settings, editor_launcher);
        let output = WorkflowOutputUsecase::new(node_artifacts);
        Self {
            definitions,
            trees,
            processes,
            definition_commands,
            facet_commands,
            output,
            worktrees,
            execution_archives,
            workspace_nodes,
            workspace_query,
            retained_trees: Default::default(),
            diagnostics,
            definition_query,
            facet_query,
        }
    }

    /// 実行状況を取得し、定義一覧の読み取りへ渡す。
    pub async fn list_workflow_summaries(&self) -> Result<Vec<WorkflowSummaryDto>, WorkflowError> {
        let running = self
            .workspace_query
            .execution_summaries(None, Some(ExecutionStatusFilter::Active))
            .await?;
        self.definition_query.list_workflows(&running)
    }

    /// 指定した実行木の状態を取得する。
    pub async fn get_execution_state(
        &self,
        execution_id: &str,
    ) -> Result<Option<ExecutionTree>, WorkflowError> {
        let execution_id = ExecutionTreeId::new(execution_id.to_string())?;
        let Some((tree, _)) = self.trees.find(&execution_id).await? else {
            return Ok(None);
        };
        let presences = match self.processes.as_deref() {
            Some(processes) => Some(
                tree.node_executions
                    .iter()
                    .map(|node| {
                        read_process_presence(processes, &tree, Some(node))
                            .map(|presence| (node.id.clone(), presence))
                    })
                    .collect::<Result<std::collections::HashMap<_, _>, WorkflowError>>()?,
            ),
            None => None,
        };
        Ok(Some(
            tree.read_model_with_process_presence(presences.as_ref()),
        ))
    }

    pub async fn resolve_worktree_path(
        &self,
        worktree_path: &str,
    ) -> Result<String, WorkflowError> {
        self.worktrees.resolve(worktree_path).await
    }

    /// 定義を取得し、存在しない場合は空を返す。
    pub fn get_workflow(
        &self,
        file_stem: &str,
    ) -> Result<Option<WorkflowDefinition>, WorkflowError> {
        let name = WorkflowDefinitionName::new(file_stem.to_string())?;
        self.definitions.find(Some(name.as_str()))
    }

    /// 指定した種類の Facet 一覧を取得する。
    pub fn list_facet_summaries(
        &self,
        kind: FacetKind,
    ) -> Result<Vec<FacetSummaryDto>, WorkflowError> {
        self.facet_query.list_facet_summaries(kind)
    }

    pub fn open_workflow_in_editor(&self, name: &str) -> Result<(), WorkflowError> {
        self.definition_commands.open_in_editor(name)
    }

    /// サーバの定義フォルダを外部エディタで開く。
    pub fn open_workflow_directory_in_editor(&self) -> Result<(), WorkflowError> {
        self.definition_commands.open_directory_in_editor()
    }

    pub fn open_facet_in_editor(&self, kind: FacetKind, key: &str) -> Result<(), WorkflowError> {
        self.facet_commands.open_in_editor(kind, key)
    }

    /// 指定した対象の診断を取得する。
    pub fn diagnose_all(
        &self,
        target: WorkflowDiagnosticsTarget,
    ) -> Result<diagnostic_dto::DiagnosticReport, WorkflowError> {
        self.diagnostics.diagnose_all(target)
    }

    pub async fn get_output(
        &self,
        execution_id: &str,
        node_name: &str,
    ) -> Result<Option<crate::domain::workflow::Artifact>, WorkflowError> {
        self.output.get_output(execution_id, node_name).await
    }
}

/// 実行木 `tree` の NodeExecution `node` の process の有無を、`processes` から読む。
///
/// 読むのは、NodeExecution 自身が接続した Session（`ExecutionTree::connected_session`）の process である。
/// 新しい attempt に置き換えてよいかと、相手の Session に入力を渡せるかを決めるのに使う。
/// 行の表示が読む process（`ExecutionTree::terminal_session`）は、行の Terminal が対象にする Session の
/// もので、別の問いである。まだ Session を接続していない NodeExecution は、自分の process を持たない。
/// NodeExecution が無いときは、process は無いものとして既定の値を返す。
/// 読めないときは `processes` の失敗をそのまま返す。
pub(crate) fn read_process_presence(
    processes: &dyn NodeProcessReader,
    tree: &crate::domain::workflow::entities::workflow_execution::ExecutionTree,
    node: Option<&crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecution>,
) -> Result<crate::domain::workflow::NodeProcessPresence, WorkflowError> {
    let Some(node) = node else {
        return Ok(crate::domain::workflow::NodeProcessPresence::default());
    };
    processes.presence(
        &tree.workspace_identity,
        &node.id,
        node.kind,
        tree.connected_session(&node.id),
    )
}

/// 再試行の判断に使った失敗 `failure` を、同じ文言の workflow の失敗にする。
///
/// 版の競合は `WorkflowError::Conflict` にする。それ以外は `failure` の種類を持つ技術的な失敗にし、
/// 版の競合でない業務の失敗は、種類を分けない技術的な失敗にする。
pub(crate) fn work_failure_error(failure: crate::usecase::failure::WorkFailure) -> WorkflowError {
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    use crate::usecase::failure::{BusinessFailure, Failure};
    let nature = match failure.kind {
        Failure::Business(BusinessFailure::VersionConflict) => {
            return WorkflowError::Conflict(failure.message)
        }
        Failure::Business(BusinessFailure::Other) => TechnicalFailureNature::Other,
        Failure::Technical(nature) => nature,
    };
    WorkflowError::Technical(
        TechnicalFailure {
            nature,
            message: failure.message,
        }
        .into(),
    )
}

#[cfg(feature = "test-support")]
pub(crate) use workspace_node_command::{
    WorkspaceNodeApprovalTarget, WorkspaceNodeRetryTarget, WorkspaceSessionNodeRenameTarget,
};

#[cfg(feature = "test-support")]
impl WorkflowUsecase {
    pub fn test_replace_managed_worktree_gateway(
        &mut self,
        worktrees: std::sync::Arc<dyn ManagedWorktreeService>,
    ) {
        self.worktrees = worktrees;
    }

    pub fn test_replace_workspace_tree_repository(
        &mut self,
        workspace_nodes: std::sync::Arc<dyn crate::domain::workspace_tree::WorkspaceTreeRepository>,
    ) {
        self.workspace_nodes = workspace_nodes;
    }
}

#[cfg(test)]
pub(crate) use crate::usecase::workflow::test_helpers::NoopArchiveRepository;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_helpers;

#[cfg(test)]
#[path = "mod_test.rs"]
pub(crate) mod mod_tests;
