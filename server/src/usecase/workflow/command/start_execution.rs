use std::sync::Arc;

use crate::domain::agent_session::ProviderAvailabilityReader;
use crate::domain::workflow::entities::workflow_execution::ExecutionTree;
use crate::domain::workflow::services::validation::validate_workflow_shape;
use crate::domain::workflow::{
    ExecutionTreeRepository, FacetRepository, IsolatedWorktreeService, ManagedWorktreeService,
    NodeDefinitionIdSource, WorkflowDefinitionName, WorkflowDefinitionRepository, WorkflowError,
};
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::workflow::execution_progress::ExecutionProgressUsecase;
use crate::usecase::workflow::facet::load_workflow_facet_contents;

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
    facets: Arc<dyn FacetRepository>,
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
        facets: Arc<dyn FacetRepository>,
        isolated_worktrees: Arc<dyn IsolatedWorktreeService>,
        trees: Arc<dyn ExecutionTreeRepository>,
    ) -> Self {
        Self {
            worktrees,
            progress,
            definitions,
            definition_ids,
            providers,
            facets,
            isolated_worktrees,
            trees,
            preflight: WorkflowRuntimeCommandPreflight,
        }
    }

    /// 実行木を開始し、その ID を返す。
    ///
    /// 定義の検査と provider の確認は、事実を追記する前に済ませる。
    /// Session が参照する Facet を読めることも、事実を追記する前に確かめる。
    /// どれかが失敗したら、何も記録せずに失敗を返す。
    /// 開始の事実を追記した後に Node の失敗を記録できなかったときは、失敗を返す。
    /// このとき実行木は記録済みである。
    pub(crate) async fn execute(
        &self,
        command: StartExecutionCommand,
    ) -> Result<String, WorkflowError> {
        self.preflight.validate_start_execution(&command)?;
        let worktree_path = self.worktrees.resolve(&command.worktree_path).await?;
        let worktree_path = WorkspaceIdentity::new(worktree_path).as_str().to_string();
        let workflow_name = WorkflowDefinitionName::new(command.workflow_name)?;
        let content = self.definitions.get_content_by_name(&workflow_name).await?;

        validate_workflow_shape(&content)?;
        let workflow = content.load(&mut || self.definition_ids.next_id())?;
        workflow.ensure_providers_available(&|provider| self.providers.is_available(provider))?;
        load_workflow_facet_contents(&workflow, self.facets.as_ref())?;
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
        let applied = execution.start_root(
            &mut || self.progress.node_execution_ids.next_id(),
            &mut || self.definition_ids.next_id(),
            now,
        )?;

        self.trees.append_start(&applied.facts).await?;

        self.progress
            .finish_control_plane_commit(&worktree_path, &execution.id, Some(applied.decision))
            .await?;
        Ok(execution_id)
    }
}
