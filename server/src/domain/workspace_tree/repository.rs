use super::{WorkspaceIdentity, WorkspaceTree, WorkspaceTreeNode};

/// Read-only port for restoring a Workspace aggregate from canonical indexed
/// records. There is intentionally no save/CAS operation.
#[async_trait::async_trait]
pub trait WorkspaceTreeRepository: Send + Sync {
    /// 全 Workspace の実行木を取得する。
    ///
    /// 読み込めない実行木は、失敗の並びに入れず、属する Workspace の木に、状態が
    /// 「読み込めない」の実行として入れる。失敗の並びに入るのは、保存された内容以外が原因の失敗である。
    /// 最初の事実が持つ所属の情報を読めない実行木は、どちらにも入れない。
    async fn load_all_trees(
        &self,
    ) -> Result<
        (
            Vec<WorkspaceTree>,
            Vec<(String, crate::domain::workflow::WorkflowError)>,
        ),
        crate::domain::workflow::WorkflowError,
    >;

    /// 複数の Workspace の実行木をまとめて読む。結果は指定した順に並ぶ。
    /// 実行木を持たない Workspace は空の木になる。
    ///
    /// 読み込めない実行木は、その Workspace の木に、状態が「読み込めない」の実行として入れる。
    /// 読み込めない実行木があっても、その Workspace の読み取りは成功する。
    /// 最初の事実が持つ所属の情報を読めない実行木は、どの木にも入れない。
    async fn load_trees(
        &self,
        workspace_identities: &[WorkspaceIdentity],
    ) -> Vec<Result<WorkspaceTree, crate::domain::workflow::WorkflowError>>;

    /// 1 本の実行木だけを持つ Workspace の木を読む。
    /// 読み込めない実行木は、状態が「読み込めない」の実行だけを持つ木になる。
    async fn load_execution_tree(
        &self,
        workspace_identity: &WorkspaceIdentity,
        execution_id: &str,
    ) -> Result<Option<WorkspaceTree>, crate::domain::workflow::WorkflowError>;

    async fn load_node_by_session_id(
        &self,
        workspace_identity: &WorkspaceIdentity,
        session_id: &str,
    ) -> Result<Option<WorkspaceTreeNode>, crate::domain::local_event::LocalEventQueryError>;

    /// Workspace の節を読む。読み込めない実行木は節を持たないので、探す対象にならない。
    async fn load_node(
        &self,
        workspace_identity: &WorkspaceIdentity,
        node_id: &str,
    ) -> Result<Option<WorkspaceTreeNode>, crate::domain::local_event::LocalEventQueryError>;
}
