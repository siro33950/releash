use crate::domain::workflow::{ExecutionStatusFilter, WorkflowError, WorkflowExecutionSummary};
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::workflow::WorkspaceNodeDetailDto;

/// The one backend-owned read contract shared by every client surface.
#[async_trait::async_trait]
pub trait WorkspaceQueryService: Send + Sync {
    async fn resolve_session_nodes(
        &self,
        workspace_identity: &WorkspaceIdentity,
        node_ids: &[String],
    ) -> SessionNodeResolutionDto;

    /// Node の詳細を読む。読み込めない実行木は Node を持たないので、探す対象にならない。
    /// 同じ Workspace に読み込めない実行木があっても、読み取りは成功する。
    async fn node_detail(
        &self,
        workspace_identity: &WorkspaceIdentity,
        node_id: &str,
    ) -> Result<Option<WorkspaceNodeDetailDto>, WorkflowError>;

    async fn node_artifact(
        &self,
        node_execution_id: &str,
    ) -> Result<crate::usecase::workflow::WorkflowGetOutputResult, WorkflowError>;

    /// workflow として起動した実行木の要約を読む。
    ///
    /// 読み込めない実行木があっても、読み取りは成功する。読み込めない実行木は、状態が
    /// `ExecutionStatus::Unreadable` の要約になり、`ExecutionStatusFilter::Active` には当たらない。
    /// 最初の事実が持つ所属の情報を読めない実行木は返さない。
    async fn execution_summaries(
        &self,
        workspace_identity: Option<&WorkspaceIdentity>,
        status: Option<ExecutionStatusFilter>,
    ) -> Result<Vec<WorkflowExecutionSummary>, WorkflowError>;
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionNodeResolutionDto {
    pub sessions: std::collections::HashMap<String, String>,
    pub failures: Vec<SessionNodeResolutionFailureDto>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionNodeResolutionFailureDto {
    pub reference_id: String,
    pub failure: crate::domain::failure::WorkFailure,
}
