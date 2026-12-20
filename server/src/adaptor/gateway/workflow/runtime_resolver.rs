use std::path::Path;
use std::sync::Arc;

use crate::domain::app_config::AppConfigRepository;
use crate::domain::workflow::WorkflowDefinitionContent;
use crate::domain::workflow::{ManagedWorktreeService, WorkflowError};
use crate::usecase::git_usecase::GitUsecase;

#[derive(Debug)]
pub enum WorkflowDefinitionResolverError {
    InvalidWorkflow(String),
    Infrastructure(String),
}

impl std::fmt::Display for WorkflowDefinitionResolverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidWorkflow(message) | Self::Infrastructure(message) => {
                write!(f, "{message}")
            }
        }
    }
}

/// Runtime start の外部識別子はファイル名ではなく WorkflowDefinitionContent.name である。
///
/// ユーザーが YAML を直接編集・rename した場合も同じ規則を保つため、全 definition の
/// name を読んで候補を絞り、一致した定義だけを完全に読み込む。複数ファイル（または builtin）が同じ name を
/// 宣言した状態を先勝ちにすると実行対象が directory iteration order に依存するため、
/// §7 の閉じた code 表で workflow name の妥当性にも使われる WFS006 Diagnostic として
/// 明示的に拒否する（表にない新 code は追加しない）。
pub fn resolve_workflow_by_name(
    workflows_dir: &Path,
    facets_base_dir: &Path,
    workflow_name: &str,
) -> Result<WorkflowDefinitionContent, WorkflowDefinitionResolverError> {
    let mut matches = Vec::new();
    let mut exact_file_error = None;

    if workflows_dir.exists() {
        let entries = std::fs::read_dir(workflows_dir).map_err(|error| {
            WorkflowDefinitionResolverError::Infrastructure(format!(
                "workflow directory read failed: {error}"
            ))
        })?;
        let mut paths = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                crate::adaptor::gateway::workflow::storage::workflow_source_format(path).is_some()
            })
            .collect::<Vec<_>>();
        paths.sort();

        for path in paths {
            let result = (|| {
                let content =
                    std::fs::read_to_string(&path).map_err(super::storage::StorageError::from)?;
                let diagnosis =
                    super::storage::diagnose_workflow_file(&path, &content, workflows_dir);
                let loaded = super::storage::diagnosed_workflow(diagnosis)?;
                if loaded.workflow.name != workflow_name {
                    return Ok(None);
                }
                super::storage::resolve_and_validate_workflow_facets(
                    &loaded.workflow,
                    facets_base_dir,
                    &loaded.node_spans,
                )?;
                Ok::<_, super::storage::StorageError>(Some(loaded.workflow))
            })();
            match result {
                Ok(Some(workflow)) => matches.push((path.display().to_string(), workflow)),
                Ok(None) => {}
                Err(error) => {
                    if path.file_stem().and_then(|stem| stem.to_str()) == Some(workflow_name) {
                        log::warn!("workflow definition skipped: {}: {error}", path.display());
                        exact_file_error = Some(error.to_string());
                    } else {
                        log::debug!("workflow definition skipped: {}: {error}", path.display());
                    }
                }
            }
        }
    }

    for summary in crate::adaptor::gateway::workflow::builtin::list_builtin_workflows() {
        if summary.name != workflow_name {
            continue;
        }
        match crate::adaptor::gateway::workflow::builtin::load_builtin_workflow_resolved(
            &summary.name,
            facets_base_dir,
        ) {
            Ok(Some(workflow)) if workflow.name == workflow_name => {
                matches.push((format!("builtin:{}", summary.name), workflow));
            }
            Ok(_) => {}
            Err(error) => {
                log::warn!(
                    "builtin workflow definition skipped: {}: {error}",
                    summary.name
                );
            }
        }
    }

    match matches.len() {
        0 => Err(WorkflowDefinitionResolverError::InvalidWorkflow(
            exact_file_error
                .unwrap_or_else(|| format!("ワークフロー '{workflow_name}' が見つかりません")),
        )),
        1 => Ok(matches.pop().expect("one workflow match").1),
        _ => {
            let sources = matches
                .iter()
                .map(|(source, _)| source.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Err(WorkflowDefinitionResolverError::InvalidWorkflow(
                crate::domain::workflow::WorkflowError::Diagnostics(vec![
                    crate::domain::workflow::value_objects::diagnostic::DiagnosticItem::new(
                        "WFS006",
                        crate::domain::workflow::value_objects::diagnostic::Severity::Error,
                        crate::domain::workflow::value_objects::diagnostic::DiagnosticStage::ParseShape,
                        None,
                        format!("workflow name '{workflow_name}' is duplicated: {sources}"),
                    ),
                ]).to_string(),
            ))
        }
    }
}

pub struct AppConfigManagedWorktreeResolver {
    usecase: Arc<GitUsecase>,
    config: Arc<dyn AppConfigRepository>,
}

impl AppConfigManagedWorktreeResolver {
    pub fn new(usecase: Arc<GitUsecase>, config: Arc<dyn AppConfigRepository>) -> Self {
        Self { usecase, config }
    }
}

#[async_trait::async_trait]
impl ManagedWorktreeService for AppConfigManagedWorktreeResolver {
    async fn resolve(&self, worktree_path: &str) -> Result<String, WorkflowError> {
        super::worktree_gateway::canonicalize_managed_worktree_path(
            Arc::clone(&self.usecase),
            Arc::clone(&self.config),
            worktree_path.to_string(),
        )
        .await
        .map_err(|error| match error {
            super::worktree_gateway::ManagedWorktreeFailure::Technical(error) => error,
            super::worktree_gateway::ManagedWorktreeFailure::Rejected(message) => {
                WorkflowError::validation(message)
            }
        })
    }
}
