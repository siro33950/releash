use std::sync::Arc;

use crate::domain::agent_session::ProviderAvailabilityReader;
use crate::domain::workflow::entities::workflow_execution::ExecutionTree;
use crate::domain::workflow::services::validation::validate_workflow_shape;
use crate::domain::workflow::{
    DefinitionOrigins, ExecutionTreeRepository, IsolatedWorktreeService, ManagedWorktreeService,
    NodeDefinitionIdSource, PromptFileRepository, WorkflowDefinitionRepository, WorkflowError,
};
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::workflow::execution_progress::ExecutionProgressUsecase;
use crate::usecase::workflow::layers::DefinitionLayers;
use crate::usecase::workflow::prompt::resolve_definition_prompts;

use super::preflight::WorkflowRuntimeCommandPreflight;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartExecutionCommand {
    pub workflow_name: String,
    pub worktree_path: String,
    pub request: Option<String>,
}

#[derive(Clone)]
pub(crate) struct WorkflowStartExecutionUsecase {
    worktrees: Arc<dyn ManagedWorktreeService>,
    progress: ExecutionProgressUsecase,
    definitions: Arc<dyn WorkflowDefinitionRepository>,
    definition_ids: Arc<dyn NodeDefinitionIdSource>,
    providers: Arc<dyn ProviderAvailabilityReader>,
    prompts: Arc<dyn PromptFileRepository>,
    layers: DefinitionLayers,
    isolated_worktrees: Arc<dyn IsolatedWorktreeService>,
    trees: Arc<dyn ExecutionTreeRepository>,
    preflight: WorkflowRuntimeCommandPreflight,
}

impl WorkflowStartExecutionUsecase {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        worktrees: Arc<dyn ManagedWorktreeService>,
        progress: ExecutionProgressUsecase,
        definitions: Arc<dyn WorkflowDefinitionRepository>,
        definition_ids: Arc<dyn NodeDefinitionIdSource>,
        providers: Arc<dyn ProviderAvailabilityReader>,
        prompts: Arc<dyn PromptFileRepository>,
        origins: DefinitionOrigins,
        isolated_worktrees: Arc<dyn IsolatedWorktreeService>,
        trees: Arc<dyn ExecutionTreeRepository>,
    ) -> Self {
        let layers = DefinitionLayers::new(origins, worktrees.clone());
        Self {
            worktrees,
            progress,
            definitions,
            definition_ids,
            providers,
            prompts,
            layers,
            isolated_worktrees,
            trees,
            preflight: WorkflowRuntimeCommandPreflight,
        }
    }

    /// 実行木を開始し、その ID を返す。
    ///
    /// 定義と PromptFile は、起動の対象の worktree の層の並び（`DefinitionLayers::resolve`）から探す。
    /// 並びは、起動のたびに決め直す。信用していない Repository の worktree では、リポジトリの層の定義、
    /// 部品、PromptFile は使わず、利用者の層と builtin から探す。追加の確認は求めない。
    /// 起動する定義は、目録が `workflow_name` の名前で使うと決めた定義である。
    /// 名前の規則に合わないファイル名の定義も目録から選び、その定義の Diagnostic で失敗する。
    /// 近い層に同じ名前の定義があれば、誤りがあっても遠い層の定義は使わない。
    /// 定義の検査と provider の確認は、事実を追記する前に済ませる。
    /// Session が参照する PromptFile を読めることと、本文が定義に合うことは、定義の検査
    /// （`WorkflowDefinition::startable_content`）が、事実を追記する前に確かめる。
    /// どれかが失敗したら、何も記録せずに失敗を返す。
    /// 実行木を始める `ExecutionTree::start` に、検査に使った PromptFile を渡す。返った開始の記録
    /// （`ExecutionTreeStart`）が、開始の事実と開始時の本文（`StartedPrompts`）を持つ。それを記録する。
    /// 始まった実行は、Session に送る PromptFile の指示を、この本文から組み立てる。
    /// 開始の事実を追記した後に Node の失敗を記録できなかったときは、失敗を返す。
    /// このとき実行木は記録済みである。
    pub(crate) async fn execute(
        &self,
        command: StartExecutionCommand,
    ) -> Result<String, WorkflowError> {
        self.preflight.validate_start_execution(&command)?;
        let worktree = self.worktrees.resolve(&command.worktree_path).await?;
        let origins = self.layers.for_worktree(&worktree);
        let worktree_path = WorkspaceIdentity::new(worktree.into_path())
            .as_str()
            .to_string();
        let catalog = self.definitions.catalog(&origins).await?;
        let definition = self
            .definitions
            .get(&origins, catalog.get(&command.workflow_name)?)
            .await?;
        let prompts = resolve_definition_prompts(
            std::slice::from_ref(&definition),
            &origins,
            self.prompts.as_ref(),
        )
        .await?;
        let content = definition.startable_content(&prompts)?;

        validate_workflow_shape(content)?;
        let workflow = content.load(&mut || self.definition_ids.next_id())?;
        workflow.ensure_providers_available(&|provider| self.providers.is_available(provider))?;
        let repository_root = self
            .isolated_worktrees
            .repository_root(&worktree_path)
            .await?;

        let now = self.progress.clock.now();
        let id = self.trees.next_id();
        let execution_id = id.as_str().to_string();
        let mut execution = ExecutionTree::create(
            id,
            workflow,
            worktree_path.clone(),
            repository_root,
            command.request,
            now,
        );
        let (start, decision) = execution.start(
            &mut || self.progress.node_execution_ids.next_id(),
            &mut || self.definition_ids.next_id(),
            &prompts,
            now,
        )?;

        self.trees.append_start(&start).await?;

        self.progress
            .finish_control_plane_commit(&worktree_path, &execution.id, Some(decision))
            .await?;
        Ok(execution_id)
    }
}
