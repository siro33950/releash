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
pub(crate) mod layers;
mod node_session;
pub(crate) mod node_startup;
pub(crate) mod output;
pub(crate) mod prompt;
pub(crate) mod runtime_command;
pub(crate) mod startup;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_support;
pub(crate) mod user_layer;
mod workspace_node_command;
pub(crate) mod workspace_tree;

use crate::domain::external_editor::{EditorLauncherGateway, EditorSettingsGateway};
use crate::domain::workflow::services::diagnosis;
use crate::domain::workflow::services::prompt_loading::{PromptReferences, ReferencedPrompt};
use crate::domain::workflow::value_objects::diagnostic::{DiagnosticItem, DiagnosticReport};
use crate::domain::workflow::{
    CatalogEntry, DefinitionOrigins, ExecutionStatusFilter, ExecutionTree,
    ExecutionTreeArchiveRepository, ExecutionTreeId, ExecutionTreeRepository,
    ManagedWorktreeService, NodeProcessReader, PromptFileRepository, PromptKind, RepositoryLayer,
    WorkflowDefinition, WorkflowDefinitionRepository, WorkflowDiagnosticsTarget,
    WorkflowDirectoryService, WorkflowError,
};

use definition::WorkflowDefinitionUsecase;
use layers::DefinitionLayers;
pub use node_session::NodeSessionService;
pub(crate) use output::WorkflowOutputUsecase;
use prompt::{resolve_definition_prompts, resolve_prompts, WorkflowPromptUsecase};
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

/// 定義と PromptFile の操作、および workflow の読み取りの入口。
#[derive(Clone)]
pub struct WorkflowUsecase {
    definitions: std::sync::Arc<dyn WorkflowDefinitionRepository>,
    prompts: std::sync::Arc<dyn PromptFileRepository>,
    /// 対象の worktree について、定義と PromptFile を探す層の並びを決める手順。
    layers: DefinitionLayers,
    trees: std::sync::Arc<dyn ExecutionTreeRepository>,
    processes: Option<std::sync::Arc<dyn NodeProcessReader>>,
    definition_commands: WorkflowDefinitionUsecase,
    prompt_commands: WorkflowPromptUsecase,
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
    ///
    /// `origins` は、worktree を対象にしないときの層の並びである。利用者の層と builtin を持つ。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        trees: std::sync::Arc<dyn ExecutionTreeRepository>,
        processes: Option<std::sync::Arc<dyn NodeProcessReader>>,
        definitions: std::sync::Arc<dyn WorkflowDefinitionRepository>,
        prompts: std::sync::Arc<dyn PromptFileRepository>,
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
        let layers = DefinitionLayers::new(origins, worktrees.clone());
        let definition_commands = WorkflowDefinitionUsecase::new(
            definitions.clone(),
            layers.clone(),
            editor_settings.clone(),
            editor_launcher.clone(),
            directory_service,
        );
        let prompt_commands = WorkflowPromptUsecase::new(
            prompts.clone(),
            layers.clone(),
            editor_settings,
            editor_launcher,
        );
        let output = WorkflowOutputUsecase::new(node_artifacts);
        Self {
            definitions,
            prompts,
            layers,
            trees,
            processes,
            definition_commands,
            prompt_commands,
            output,
            worktrees,
            execution_archives,
            workspace_nodes,
            workspace_query,
            retained_trees: Default::default(),
        }
    }

    /// worktree `worktree` を対象にした目録の定義を全件、実行が続いているかとともに返す。隠れた定義も含む。
    ///
    /// `worktree` が None のときは、worktree を対象にせず、利用者の層と builtin の目録から返す。
    /// 並びは `WorkflowCatalog::entries` の順である。
    /// 実行が続いているかは、`worktree` に関わらず、全部の worktree で続いている実行から
    /// `WorkflowDefinition::is_running` が決める。
    pub async fn list_workflow_summaries(
        &self,
        worktree: Option<&str>,
    ) -> Result<Vec<(WorkflowDefinition, bool)>, WorkflowError> {
        let running = self
            .workspace_query
            .execution_summaries(None, Some(ExecutionStatusFilter::Active))
            .await?;
        let origins = self.layers.resolve(worktree).await?;
        let catalog = self.definitions.catalog(&origins).await?;
        Ok(self
            .get_definitions(&origins, catalog.entries())
            .await?
            .into_iter()
            .map(|definition| {
                let is_running = definition.is_running(&running);
                (definition, is_running)
            })
            .collect())
    }

    /// 層の並び `origins` の目録の定義 `entries` を、順に取得する。
    async fn get_definitions<'a>(
        &self,
        origins: &DefinitionOrigins,
        entries: impl IntoIterator<Item = &'a CatalogEntry>,
    ) -> Result<Vec<WorkflowDefinition>, WorkflowError> {
        let mut definitions = Vec::new();
        for entry in entries {
            definitions.push(self.definitions.get(origins, entry).await?);
        }
        Ok(definitions)
    }

    /// 層の並び `origins` の、隠れていない定義から PromptFile への参照を集める。
    async fn prompt_references(
        &self,
        origins: &DefinitionOrigins,
    ) -> Result<PromptReferences, WorkflowError> {
        let catalog = self.definitions.catalog(origins).await?;
        let definitions = self.get_definitions(origins, catalog.used()).await?;
        Ok(PromptReferences::new(&definitions))
    }

    /// 参照 `references` の PromptFile を層の並び `origins` から解決し、参照と組にして返す。
    /// 本文を読むのは、`references` のパスだけである。
    async fn referenced_prompts(
        &self,
        origins: &DefinitionOrigins,
        references: PromptReferences,
    ) -> Result<Vec<ReferencedPrompt>, WorkflowError> {
        let prompts = resolve_prompts(references.paths(), origins, self.prompts.as_ref()).await?;
        Ok(references.resolve(&prompts))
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

    /// 登録した Repository の worktree の path `worktree_path` を、正規の path にして返す。
    pub async fn resolve_worktree_path(
        &self,
        worktree_path: &str,
    ) -> Result<String, WorkflowError> {
        Ok(self.worktrees.resolve(worktree_path).await?.into_path())
    }

    /// worktree `worktree` のリポジトリの層を、その Repository の信用と、層のディレクトリがあるかとともに返す。
    ///
    /// 画面が、信用するかを利用者に尋ねるかを決めるのに使う。サーバがその層を読むかは、
    /// `RepositoryLayer::usage` が決める。登録した Repository の worktree でない path では失敗する。
    pub async fn repository_layer(&self, worktree: &str) -> Result<RepositoryLayer, WorkflowError> {
        self.layers.repository_layer(worktree).await
    }

    /// worktree `worktree` を対象に、名前 `name` で使われる定義を、その定義の Diagnostic とともに取得する。
    /// その名前の定義が無ければ None を返す。
    ///
    /// `worktree` が None のときは、worktree を対象にせず、利用者の層と builtin から選ぶ。
    /// 同じ対象の一覧と同じ目録から選ぶので、一覧に出た名前では、一覧と同じ層の同じファイルの定義を返す。
    /// 内容を解釈できなかった定義も返す。Diagnostic は、起動と診断と同じ
    /// `WorkflowDefinition::diagnostics` が決める。
    pub async fn get_workflow(
        &self,
        worktree: Option<&str>,
        name: &str,
    ) -> Result<Option<(WorkflowDefinition, Vec<DiagnosticItem>)>, WorkflowError> {
        let origins = self.layers.resolve(worktree).await?;
        let catalog = self.definitions.catalog(&origins).await?;
        let Some(entry) = catalog.find(name) else {
            return Ok(None);
        };
        let definition = self.definitions.get(&origins, entry).await?;
        let prompts = resolve_definition_prompts(
            std::slice::from_ref(&definition),
            &origins,
            self.prompts.as_ref(),
        )
        .await?;
        let diagnostics = definition.diagnostics(&prompts);
        Ok(Some((definition, diagnostics)))
    }

    /// worktree `worktree` で起動する workflow を選ぶための、workflow の名前の一覧を返す。
    ///
    /// 名前ごとに 1 件で、その worktree の層の並びで、その名前で使われる定義（`WorkflowCatalog::used`）の名前である。
    /// 隠れた定義の分は無い。定義ファイルは解釈しない。
    /// 信用していない Repository の worktree では、リポジトリの層の定義の名前は無い。
    pub async fn list_workflow_names(&self, worktree: &str) -> Result<Vec<String>, WorkflowError> {
        let origins = self.layers.resolve(Some(worktree)).await?;
        let catalog = self.definitions.catalog(&origins).await?;
        Ok(catalog
            .used()
            .into_iter()
            .map(|entry| entry.name().to_string())
            .collect())
    }

    /// worktree `worktree` を対象に、隠れていない定義から種類 `kind` で参照された PromptFile の一覧を取得する。
    ///
    /// `worktree` が None のときは、worktree を対象にしない。
    pub async fn list_prompts(
        &self,
        worktree: Option<&str>,
        kind: PromptKind,
    ) -> Result<Vec<ReferencedPrompt>, WorkflowError> {
        let origins = self.layers.resolve(worktree).await?;
        let references = self.prompt_references(&origins).await?.of_kind(kind);
        self.referenced_prompts(&origins, references).await
    }

    /// worktree `worktree` を対象に、隠れていない定義から種類 `kind` で参照された、パス `path` の PromptFile を取得する。
    ///
    /// `worktree` が None のときは、worktree を対象にしない。
    /// その種類でどの定義からも参照されていなければ None を返す。
    pub async fn get_prompt(
        &self,
        worktree: Option<&str>,
        kind: PromptKind,
        path: &str,
    ) -> Result<Option<ReferencedPrompt>, WorkflowError> {
        let origins = self.layers.resolve(worktree).await?;
        let references = self.prompt_references(&origins).await?.only(kind, path);
        Ok(self.referenced_prompts(&origins, references).await?.pop())
    }

    /// worktree `worktree` を対象に、名前 `name` で使われる定義を外部エディタで開く。
    ///
    /// `worktree` が None のときは、worktree を対象にしない。
    pub async fn open_workflow_in_editor(
        &self,
        worktree: Option<&str>,
        name: &str,
    ) -> Result<(), WorkflowError> {
        self.definition_commands
            .open_in_editor(worktree, name)
            .await
    }

    /// 利用者の層のディレクトリを外部エディタで開く。
    pub fn open_workflow_directory_in_editor(&self) -> Result<(), WorkflowError> {
        self.definition_commands.open_directory_in_editor()
    }

    /// worktree `worktree` を対象に、パス `path` で使われる PromptFile を外部エディタで開く。
    ///
    /// `worktree` が None のときは、worktree を対象にしない。
    pub async fn open_prompt_in_editor(
        &self,
        worktree: Option<&str>,
        path: &str,
    ) -> Result<(), WorkflowError> {
        self.prompt_commands.open_in_editor(worktree, path).await
    }

    /// 対象 `target` の定義と PromptFile を診断し、その結果を返す。
    ///
    /// 定義と PromptFile は、同じ対象の一覧、詳細、起動と同じ層の並び、同じ目録、同じ PromptFile の解決で決める。
    /// worktree を対象にした診断では、その worktree の層の並びを使う。登録した Repository の worktree でなければ、
    /// 診断せずに失敗する。
    /// 利用者が指定したディレクトリの診断では、そのディレクトリを利用者の層として扱う。
    pub async fn diagnose_all(
        &self,
        target: WorkflowDiagnosticsTarget,
    ) -> Result<DiagnosticReport, WorkflowError> {
        let applied = self.layers.resolve(target.worktree()).await?;
        let origins = target.origins(&applied);
        let layer_present = self.layers.layer_present(&origins).await?;
        let catalog = self.definitions.catalog(&origins).await?;
        let definitions = self
            .get_definitions(&origins, catalog.diagnosed(&target))
            .await?;
        let prompts =
            resolve_definition_prompts(&definitions, &origins, self.prompts.as_ref()).await?;
        Ok(diagnosis::report(
            &target,
            &origins,
            layer_present,
            &catalog,
            &definitions,
            &prompts,
        ))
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
