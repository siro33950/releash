use crate::domain::workflow::value_objects::diagnostic::DiagnosticStage;
use crate::domain::workflow::WorkflowDefinitionContent;

pub const PREDICATE_ROUTING: &str = include_str!("fixtures/valid/predicate-routing.yml");
pub const NESTED_PREDICATE: &str = "{and: [passed, {or: [clean, skipped]}]}";
pub fn predicate_yaml(on: &str) -> String {
    PREDICATE_ROUTING.replace(NESTED_PREDICATE, on)
}

#[derive(Clone)]
pub struct ConfiguredWorktreeGateway {
    repository: std::sync::Arc<crate::usecase::git_usecase::GitUsecase>,
    repo_paths: Vec<String>,
}

impl ConfiguredWorktreeGateway {
    pub fn new(
        repository: std::sync::Arc<crate::usecase::git_usecase::GitUsecase>,
        repo_paths: Vec<String>,
    ) -> Self {
        Self {
            repository,
            repo_paths,
        }
    }
}

#[async_trait::async_trait]
impl crate::domain::workflow::ManagedWorktreeService for ConfiguredWorktreeGateway {
    async fn resolve(
        &self,
        worktree_path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, crate::domain::workflow::WorkflowError>
    {
        let path = super::worktree_gateway::canonicalize_managed_worktree_path_inner(
            &self.repository,
            self.repo_paths.clone(),
            worktree_path.to_string(),
        )?;
        Ok(crate::domain::workflow::ManagedWorktree::new(
            path.clone(),
            path,
            crate::domain::workflow::RepositoryTrust::Undecided,
        ))
    }
    async fn has_repository_layer(
        &self,
        worktree: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, crate::domain::workflow::WorkflowError> {
        super::PassthroughManagedWorktreeGateway
            .has_repository_layer(worktree)
            .await
    }
}

pub fn parse_workflow_yaml(source: &str) -> Result<WorkflowDefinitionContent, serde_saphyr::Error> {
    let (name, source) = source
        .trim_start()
        .strip_prefix("name: ")
        .and_then(|s| s.split_once('\n'))
        .unwrap_or(("workflow", source));
    serde_saphyr::from_str::<super::schema::WorkflowDefinitionYaml>(source).map(|mut definition| {
        definition.name = name.to_owned();
        definition.into_content()
    })
}

pub fn expected_stage_for_code(code: &str) -> DiagnosticStage {
    match &code[..3] {
        "WFR" | "WFU" => DiagnosticStage::Resolve,
        "WFT" => DiagnosticStage::Typecheck,
        "WFC" => DiagnosticStage::ControlFlow,
        _ => DiagnosticStage::ParseShape,
    }
}
