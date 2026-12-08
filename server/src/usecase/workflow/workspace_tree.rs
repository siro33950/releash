use serde::Serialize;

use super::workspace_node_command::{
    WorkspaceNodeActionResolver, WorkspaceNodeApprovalTarget, WorkspaceNodeRetryTarget,
    WorkspaceSessionNodeRenameTarget,
};
use super::WorkflowUsecase;
use crate::domain::local_event::LocalEventQueryError;
use crate::domain::workflow::WorkflowError;
use crate::domain::workspace_tree::{WorkspaceIdentity, WorkspaceTree};
use crate::usecase::fetched::Fetched;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceNodeCapabilitiesDto {
    pub can_rename: bool,
    pub can_approve: bool,
    pub can_retry: bool,
    pub can_resume_session: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct NodeWorktreeDto {
    pub branch: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceNodeDetailDto {
    pub classification: String,
    pub node_execution_id: Option<String>,
    pub node_name: Option<String>,
    pub model: Option<String>,
    pub past_attempts: Vec<WorkspaceNodeAttemptDto>,
    pub execution_id: Option<String>,
    /// 実行木のアーカイブが、プロセスを止めることになるか。画面は、true のときに確認を出す。
    pub archive_stops_process: bool,
    pub process_presence: &'static str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<NodeWorktreeDto>,
    pub id: String,
    pub title: String,
    pub status: String,
    pub submit_received: bool,
    pub stop_received: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<&'static str>,
    pub has_artifact: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_reason: Option<String>,
    pub capabilities: WorkspaceNodeCapabilitiesDto,
    pub updated_at: f64,
    pub content: WorkspaceNodeContentDto,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceNodeAttemptDto {
    pub id: String,
    pub title: String,
    pub error_reason: Option<String>,
    pub updated_at: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WorkspaceNodeContentDto {
    Session(WorkspaceSessionNodeContentDto),
    Command(WorkspaceCommandNodeContentDto),
    Sequence,
    Fanout,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSessionNodeContentDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceCommandNodeContentDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_command: Option<String>,
    pub shell: Option<String>,
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<WorkspaceCommandResultDto>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceCommandResultDto {
    pub exit_code: i64,
    /// Milliseconds, matching the command Artifact reserved field.
    pub duration: u64,
    pub stdout: String,
    pub stderr: String,
}

impl WorkflowUsecase {
    async fn load_workspace_trees(
        &self,
        identities: &[WorkspaceIdentity],
    ) -> Vec<Result<WorkspaceTree, WorkflowError>> {
        self.workspace_nodes.load_trees(identities).await
    }

    /// 一覧に出す worktree ごとの実行木。読めなかった worktree は、最後に読めた木を残す。
    /// 指定に無い worktree の保持値は捨てる。
    ///
    /// 渡すのは Repository の走査で読めた worktree の場所なので、管理対象かは確かめ直さない。
    pub async fn retained_workspace_trees(
        &self,
        worktree_paths: &[String],
    ) -> Vec<Fetched<WorkspaceTree>> {
        let identities = worktree_paths
            .iter()
            .map(WorkspaceIdentity::new)
            .collect::<Vec<_>>();
        let results = self.load_workspace_trees(&identities).await;
        let mut retained = self.retained_trees.lock();
        retained.retain(|path, _| worktree_paths.contains(path));
        worktree_paths
            .iter()
            .zip(results)
            .map(|(path, result)| {
                let entry = retained.entry(path.clone()).or_default();
                entry.record(
                    result.map_err(|error| crate::domain::failure::WorkFailure::from_error(&error)),
                );
                entry.clone()
            })
            .collect()
    }

    pub(crate) async fn load_workspace_state(
        &self,
        repository: &dyn crate::domain::workspace_state::WorkspaceStateRepository,
        name: &str,
        path: &str,
    ) -> Result<
        (
            crate::domain::local_event::StreamVersion,
            Option<crate::domain::workspace_state::WorkspaceState>,
            Vec<crate::usecase::workspace_tree::query_service::SessionNodeResolutionFailureDto>,
            Option<crate::domain::workspace_state::WorkspaceStateError>,
        ),
        crate::domain::workspace_state::WorkspaceStateError,
    > {
        crate::usecase::workspace_state::usecase::load_workspace_state(
            repository,
            self.workspace_query.as_ref(),
            name,
            path,
        )
        .await
    }

    /// 全 Workspace の実行木を取得する。
    pub(crate) async fn execution_overview(
        &self,
    ) -> Result<
        (
            Vec<crate::domain::workspace_tree::WorkspaceTree>,
            Vec<(String, WorkflowError)>,
        ),
        WorkflowError,
    > {
        self.workspace_nodes.load_all_trees().await
    }

    /// worktree の実行木を読む。実行木を持たない worktree は空の木になる。
    pub(crate) async fn workspace_tree(
        &self,
        worktree_path: &str,
    ) -> Result<WorkspaceTree, WorkflowError> {
        let workspace = WorkspaceIdentity::new(self.resolve_worktree_path(worktree_path).await?);
        self.load_workspace_trees(&[workspace])
            .await
            .pop()
            .unwrap_or_else(|| Err(WorkflowError::NotFound(worktree_path.to_owned())))
    }

    pub(crate) async fn get_workspace_node_detail(
        &self,
        worktree_path: &str,
        node_id: &str,
    ) -> Result<Option<WorkspaceNodeDetailDto>, WorkflowError> {
        let workspace = crate::domain::workspace_tree::WorkspaceIdentity::new(
            self.resolve_worktree_path(worktree_path).await?,
        );
        self.workspace_query.node_detail(&workspace, node_id).await
    }

    pub async fn get_session_node_detail(
        &self,
        session: &crate::usecase::agent_session::AgentSessionItemDto,
    ) -> Result<Option<(crate::domain::workspace_tree::WorkspaceTreeNode, bool)>, WorkflowError>
    {
        let Some(tree) = self
            .workspace_nodes
            .load_execution_tree(
                &WorkspaceIdentity::new(session.workspace_identity.clone()),
                &session.tree_location.tree_id,
            )
            .await?
        else {
            return Ok(None);
        };
        Ok(tree
            .session_node(&session.id)
            .filter(|node| {
                node.node_execution_id.as_deref()
                    == Some(session.tree_location.node_execution_id.as_str())
            })
            .map(|node| {
                let archive_stops_process = tree.nodes().iter().any(|owner| {
                    Some(owner.id.as_str()) == node.execution_id.as_deref()
                        && owner.archive_stops_process
                });
                (node.clone(), archive_stops_process)
            }))
    }

    pub(crate) async fn get_workspace_node_artifact(
        &self,
        node_execution_id: &str,
    ) -> Result<Option<crate::domain::workflow::Artifact>, WorkflowError> {
        self.output
            .get_node_execution_output(node_execution_id)
            .await
    }

    pub(crate) async fn archive_workspace_workflow_execution(
        &self,
        runtime: &super::WorkflowRuntimeUsecase,
        worktree_path: &str,
        execution_id: &str,
    ) -> Result<(), WorkflowError> {
        self.authorize_archive_target(worktree_path, execution_id)
            .await?;
        runtime.archive_execution_tree(execution_id).await
    }

    pub(crate) async fn restore_workspace_workflow_execution(
        &self,
        runtime: &super::WorkflowRuntimeUsecase,
        worktree_path: &str,
        execution_id: &str,
    ) -> Result<(), WorkflowError> {
        self.authorize_archive_target(worktree_path, execution_id)
            .await?;
        runtime.restore_execution_tree(execution_id).await
    }

    pub async fn authorize_archive_target(
        &self,
        worktree_path: &str,
        execution_id: &str,
    ) -> Result<(), WorkflowError> {
        let tree_id = crate::domain::workflow::ExecutionTreeId::new(execution_id.to_string())?;
        let location = self.execution_archives.location(tree_id.as_str()).await?;
        if crate::domain::workspace_tree::WorkspaceIdentity::new(
            self.resolve_worktree_path(worktree_path).await?,
        ) != crate::domain::workspace_tree::WorkspaceIdentity::new(&location.workspace_identity)
        {
            return Err(WorkflowError::validation(
                "execution tree worktree does not match",
            ));
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl WorkspaceNodeActionResolver for WorkflowUsecase {
    async fn resolve_approval_target(
        &self,
        worktree_path: &str,
        node_id: &str,
    ) -> Result<WorkspaceNodeApprovalTarget, WorkflowError> {
        let workspace = crate::domain::workspace_tree::WorkspaceIdentity::new(
            self.resolve_worktree_path(worktree_path).await?,
        );
        let node = self
            .workspace_nodes
            .load_node(&workspace, node_id)
            .await
            .map_err(node_read_failure)?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Workspace node not found: {node_id}"))
            })?;
        let (Some(execution_id), Some(node_execution_id), Some(node_name)) =
            (node.execution_id, node.node_execution_id, node.node_name)
        else {
            return Err(WorkflowError::invalid_state(
                "Workspace node is not a Workflow Node",
            ));
        };
        Ok(WorkspaceNodeApprovalTarget {
            execution_id,
            node_name,
            node_execution_id,
        })
    }

    async fn resolve_retry_target(
        &self,
        worktree_path: &str,
        node_id: &str,
    ) -> Result<WorkspaceNodeRetryTarget, WorkflowError> {
        let workspace = crate::domain::workspace_tree::WorkspaceIdentity::new(
            self.resolve_worktree_path(worktree_path).await?,
        );
        let node = self
            .workspace_nodes
            .load_node(&workspace, node_id)
            .await
            .map_err(node_read_failure)?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Workspace node not found: {node_id}"))
            })?;
        let (Some(execution_id), Some(node_execution_id)) =
            (node.execution_id, node.node_execution_id)
        else {
            return Err(WorkflowError::invalid_state(
                "Workspace node is not a Workflow Node",
            ));
        };
        Ok(WorkspaceNodeRetryTarget {
            execution_id,
            node_execution_id,
        })
    }

    async fn resolve_session_resume_target(
        &self,
        worktree_path: &str,
        node_id: &str,
    ) -> Result<super::command::ResumeSessionNodeCommand, WorkflowError> {
        let workspace = crate::domain::workspace_tree::WorkspaceIdentity::new(
            self.resolve_worktree_path(worktree_path).await?,
        );
        let node = self
            .workspace_nodes
            .load_node(&workspace, node_id)
            .await
            .map_err(node_read_failure)?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Workspace node not found: {node_id}"))
            })?;
        let (Some(execution_id), Some(node_execution_id)) =
            (node.execution_id, node.node_execution_id)
        else {
            return Err(WorkflowError::invalid_state(
                "Workspace node is not a Workflow Node",
            ));
        };
        Ok(super::command::ResumeSessionNodeCommand {
            execution_id,
            node_execution_id,
        })
    }

    async fn resolve_session_rename_target(
        &self,
        worktree_path: &str,
        node_id: &str,
    ) -> Result<WorkspaceSessionNodeRenameTarget, WorkflowError> {
        let workspace = crate::domain::workspace_tree::WorkspaceIdentity::new(
            self.resolve_worktree_path(worktree_path).await?,
        );
        let node = self
            .workspace_nodes
            .load_node(&workspace, node_id)
            .await
            .map_err(node_read_failure)?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Workspace node not found: {node_id}"))
            })?;
        if !node.can_rename {
            return Err(WorkflowError::invalid_state(
                "Workspace node cannot be renamed",
            ));
        }
        let agent_session_id = node
            .session_id
            .ok_or_else(|| WorkflowError::invalid_state("Workspace Session Node is not bound"))?;
        Ok(WorkspaceSessionNodeRenameTarget { agent_session_id })
    }
}

/// Node の読み取りの失敗を、種類を保ったまま workflow の失敗にする。
fn node_read_failure(error: LocalEventQueryError) -> WorkflowError {
    let message = error.to_string();
    WorkflowError::Technical(
        crate::domain::failure::StorageFailure::from(error)
            .with_message(message)
            .into(),
    )
}
