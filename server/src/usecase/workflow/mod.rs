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

use crate::domain::external_editor::{EditorLauncherGateway, EditorSettingsGateway};
use crate::domain::workflow::services::diagnosis;
use crate::domain::workflow::services::facet_loading::{FacetReferences, ReferencedFacet};
use crate::domain::workflow::value_objects::diagnostic::{DiagnosticItem, DiagnosticReport};
use crate::domain::workflow::{
    CatalogEntry, DefinitionOrigins, ExecutionStatusFilter, ExecutionTree,
    ExecutionTreeArchiveRepository, ExecutionTreeId, ExecutionTreeRepository, FacetKind,
    FacetRepository, ManagedWorktreeService, NodeProcessReader, WorkflowDefinition,
    WorkflowDefinitionRepository, WorkflowDiagnosticsTarget, WorkflowDirectoryService,
    WorkflowError,
};

use definition::WorkflowDefinitionUsecase;
use facet::{resolve_definition_facets, resolve_facets, WorkflowFacetUsecase};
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
    facets: std::sync::Arc<dyn FacetRepository>,
    /// サーバが今使っている、定義と Facet を探す出所の並び。
    origins: DefinitionOrigins,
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
}

impl WorkflowUsecase {
    /// 操作と読み取りに使う依存先を受け取る。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        trees: std::sync::Arc<dyn ExecutionTreeRepository>,
        processes: Option<std::sync::Arc<dyn NodeProcessReader>>,
        definitions: std::sync::Arc<dyn WorkflowDefinitionRepository>,
        facets: std::sync::Arc<dyn FacetRepository>,
        origins: DefinitionOrigins,
        worktrees: std::sync::Arc<dyn ManagedWorktreeService>,
        editor_settings: std::sync::Arc<dyn EditorSettingsGateway>,
        editor_launcher: std::sync::Arc<dyn EditorLauncherGateway>,
        directory_service: std::sync::Arc<dyn WorkflowDirectoryService>,
        execution_archives: std::sync::Arc<dyn ExecutionTreeArchiveRepository>,
        workspace_nodes: std::sync::Arc<dyn crate::domain::workspace_tree::WorkspaceTreeRepository>,
        workspace_query: std::sync::Arc<dyn crate::usecase::workspace_tree::WorkspaceQueryService>,
        node_artifacts: std::sync::Arc<dyn crate::domain::workflow::NodeArtifactRepository>,
    ) -> Self {
        let definition_commands = WorkflowDefinitionUsecase::new(
            definitions.clone(),
            origins.clone(),
            editor_settings.clone(),
            editor_launcher.clone(),
            directory_service,
        );
        let facet_commands = WorkflowFacetUsecase::new(
            facets.clone(),
            origins.clone(),
            editor_settings,
            editor_launcher,
        );
        let output = WorkflowOutputUsecase::new(node_artifacts);
        Self {
            definitions,
            facets,
            origins,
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
        }
    }

    /// 目録の定義を全件、実行が続いているかとともに返す。隠れた定義も含む。
    ///
    /// 並びは `WorkflowCatalog::entries` の順である。
    pub async fn list_workflow_summaries(
        &self,
    ) -> Result<Vec<(WorkflowDefinition, bool)>, WorkflowError> {
        let running = self
            .workspace_query
            .execution_summaries(None, Some(ExecutionStatusFilter::Active))
            .await?;
        let catalog = self.definitions.catalog(&self.origins).await?;
        Ok(self
            .get_definitions(catalog.entries())
            .await?
            .into_iter()
            .map(|definition| {
                let is_running = definition.is_running(&running);
                (definition, is_running)
            })
            .collect())
    }

    /// 目録の定義 `entries` を、順に取得する。
    async fn get_definitions<'a>(
        &self,
        entries: impl IntoIterator<Item = &'a CatalogEntry>,
    ) -> Result<Vec<WorkflowDefinition>, WorkflowError> {
        let mut definitions = Vec::new();
        for entry in entries {
            definitions.push(self.definitions.get(entry).await?);
        }
        Ok(definitions)
    }

    /// サーバが今使っている出所の、隠れていない定義から Facet への参照を集める。
    async fn facet_references(&self) -> Result<FacetReferences, WorkflowError> {
        let catalog = self.definitions.catalog(&self.origins).await?;
        let definitions = self.get_definitions(catalog.used()).await?;
        Ok(FacetReferences::new(&definitions))
    }

    /// 参照 `references` の Facet を解決し、参照と組にして返す。本文を読むのは、`references` のパスだけである。
    async fn referenced_facets(
        &self,
        references: FacetReferences,
    ) -> Result<Vec<ReferencedFacet>, WorkflowError> {
        let facets =
            resolve_facets(references.paths(), &self.origins, self.facets.as_ref()).await?;
        Ok(references.resolve(&facets))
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

    /// 名前 `name` で使われる定義を、その定義の Diagnostic とともに取得する。その名前の定義が無ければ None を返す。
    ///
    /// 一覧と同じ目録から選ぶので、一覧に出た名前では、一覧と同じ出所の同じファイルの定義を返す。
    /// 内容を解釈できなかった定義も返す。Diagnostic は、起動と診断と同じ
    /// `WorkflowDefinition::diagnostics` が決める。
    pub async fn get_workflow(
        &self,
        name: &str,
    ) -> Result<Option<(WorkflowDefinition, Vec<DiagnosticItem>)>, WorkflowError> {
        let catalog = self.definitions.catalog(&self.origins).await?;
        let Some(entry) = catalog.find(name) else {
            return Ok(None);
        };
        let definition = self.definitions.get(entry).await?;
        let facets = resolve_definition_facets(
            std::slice::from_ref(&definition),
            &self.origins,
            self.facets.as_ref(),
        )
        .await?;
        let diagnostics = definition.diagnostics(&facets);
        Ok(Some((definition, diagnostics)))
    }

    /// 起動する workflow を選ぶための、workflow の名前の一覧を返す。
    ///
    /// 名前ごとに 1 件で、その名前で使われる定義（`WorkflowCatalog::used`）の名前である。
    /// 隠れた定義の分は無い。定義ファイルは解釈しない。
    pub async fn list_workflow_names(&self) -> Result<Vec<String>, WorkflowError> {
        let catalog = self.definitions.catalog(&self.origins).await?;
        Ok(catalog
            .used()
            .into_iter()
            .map(|entry| entry.name().to_string())
            .collect())
    }

    /// 隠れていない定義から種類 `kind` で参照された Facet の一覧を取得する。
    pub async fn list_facets(
        &self,
        kind: FacetKind,
    ) -> Result<Vec<ReferencedFacet>, WorkflowError> {
        let references = self.facet_references().await?.of_kind(kind);
        self.referenced_facets(references).await
    }

    /// 隠れていない定義から種類 `kind` で参照された、パス `path` の Facet を取得する。
    ///
    /// その種類でどの定義からも参照されていなければ None を返す。
    pub async fn get_facet(
        &self,
        kind: FacetKind,
        path: &str,
    ) -> Result<Option<ReferencedFacet>, WorkflowError> {
        let references = self.facet_references().await?.only(kind, path);
        Ok(self.referenced_facets(references).await?.pop())
    }

    pub async fn open_workflow_in_editor(&self, name: &str) -> Result<(), WorkflowError> {
        self.definition_commands.open_in_editor(name).await
    }

    /// サーバの定義フォルダを外部エディタで開く。
    pub fn open_workflow_directory_in_editor(&self) -> Result<(), WorkflowError> {
        self.definition_commands.open_directory_in_editor()
    }

    /// パス `path` で使われる Facet を外部エディタで開く。
    pub async fn open_facet_in_editor(&self, path: &str) -> Result<(), WorkflowError> {
        self.facet_commands.open_in_editor(path).await
    }

    /// 対象 `target` の定義と Facet を診断し、その結果を返す。
    ///
    /// 定義と Facet は、一覧、詳細、起動と同じ目録と同じ Facet の解決で決める。
    /// 利用者が指定したディレクトリの診断では、そのディレクトリを利用者の定義ディレクトリとして扱う。
    pub async fn diagnose_all(
        &self,
        target: WorkflowDiagnosticsTarget,
    ) -> Result<DiagnosticReport, WorkflowError> {
        let origins = target.origins(&self.origins);
        let catalog = self.definitions.catalog(&origins).await?;
        let definitions = self.get_definitions(catalog.diagnosed(&target)).await?;
        let facets =
            resolve_definition_facets(&definitions, &origins, self.facets.as_ref()).await?;
        Ok(diagnosis::report(&target, &catalog, &definitions, &facets))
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
/// 行の表示も、NodeExecution 自身が接続した Session の process を読む。
/// まだ Session を接続していない NodeExecution は、自分の process を持たない。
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
