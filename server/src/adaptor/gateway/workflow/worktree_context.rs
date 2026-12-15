use super::fact_log::{FactLogReadBackend, FactReadError};
use super::stored_definition;
use crate::adaptor::gateway::local_event_store::{node_events, reader::storage_unavailable};
use crate::domain::workflow::IsolatedWorktree;

pub struct StoredWorkspaceWorktreePathQuery {
    data_dir: std::path::PathBuf,
    limiter: std::sync::Arc<crate::common::retry::RetryLimiter>,
}

impl StoredWorkspaceWorktreePathQuery {
    pub fn new(
        data_dir: std::path::PathBuf,
        limiter: std::sync::Arc<crate::common::retry::RetryLimiter>,
    ) -> Self {
        Self { data_dir, limiter }
    }
}

#[async_trait::async_trait]
impl crate::usecase::workspace_tree::WorkspaceWorktreePathQuery
    for StoredWorkspaceWorktreePathQuery
{
    async fn workspace_worktree_path(
        &self,
        path: &str,
    ) -> Result<String, crate::domain::workflow::WorkflowError> {
        workspace_worktree_path_with(path, || {
            crate::adaptor::gateway::local_event_store::read_only::LocalEventReadStore::open(
                &self.data_dir,
                self.limiter.clone(),
            )
            .map(FactLogReadBackend::ReadOnly)
            .map_err(crate::domain::workflow::WorkflowError::technical)
        })
        .await
    }
}

pub async fn workspace_worktree_path_with(
    path: &str,
    backend: impl FnOnce() -> Result<FactLogReadBackend, crate::domain::workflow::WorkflowError>,
) -> Result<String, crate::domain::workflow::WorkflowError> {
    let Some((node_id, attempt)) = crate::domain::workflow::isolated_worktree_owner(path) else {
        return Ok(path.to_string());
    };
    let requested_path = path.to_string();
    backend()?
        .run_indexed(move |connection| {
            let node = node_events::latest_row_for_node(connection, node_id.as_str())
                .map_err(|error| storage_unavailable(&error))?;
            let Some(node) = node else {
                return Ok(Err("isolated worktree owner is missing".to_string()));
            };
            let root = node_events::first_row_of_tree(connection, &node.tree_id)
                .map_err(|error| storage_unavailable(&error))?;
            Ok((|| -> Result<String, String> {
                if u32::try_from(node.attempt).ok() != Some(attempt) {
                    return Err("isolated worktree attempt does not match".to_string());
                }
                let root = root.ok_or("isolated worktree execution root is missing")?;
                let header = stored_definition::read_tree_header(&root.detail)?
                    .ok_or("execution root metadata is missing")?;
                let repository_root = header
                    .repository_root
                    .as_deref()
                    .ok_or("isolated execution repository root is missing")?;
                if IsolatedWorktree::for_attempt(repository_root, &node_id, attempt).path
                    != requested_path
                {
                    return Err("isolated worktree path does not match its owner".to_string());
                }
                Ok(header.worktree_path)
            })())
        })
        .await
        .map_err(FactReadError::Query)?
        .map_err(FactReadError::Corrupt)
        .map_err(crate::domain::workflow::WorkflowError::from)
}
