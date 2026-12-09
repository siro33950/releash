//! Persistence ports for workflow.
//!
//! Implementations live in `adaptor/gateway/workflow/`; durable execution reads
//! are provided by the canonical workspace query port.

use crate::domain::workflow::entities::workflow_execution::ExecutionTree;
use crate::domain::workflow::value_objects::{
    ExecutionTreeId, ExecutionTreeRevision, FacetKind, NodeExecutionId,
};
use crate::domain::workflow::{
    Facet, PendingNodeFact, WorkflowDefinition, WorkflowDefinitionContent, WorkflowDefinitionName,
    WorkflowError,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionTreeArchiveRecord {
    pub execution_id: String,
    pub archived_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionTreeArchiveCandidate {
    pub execution_id: String,
    pub worktree_path: String,
    pub workspace_identity: String,
    pub repository_root: Option<String>,
}

/// 実行木を保存する。
#[async_trait::async_trait]
pub trait ExecutionTreeRepository: Send + Sync {
    /// まだ使われていない実行木の ID を返す。
    ///
    /// ID は UUID（version 4）を文字列にしたものである。
    fn next_id(&self) -> ExecutionTreeId;
    /// 新しい実行木の最初の事実をまとめて記録する。全部を記録するか、どれも記録しない。
    async fn append_start(&self, facts: &[PendingNodeFact]) -> Result<(), WorkflowError>;

    /// 実行木 `id` を事実から導いて返す。実行木が無いときは None。
    ///
    /// 実行木は、読んだ行の head の版とともに返す。
    /// 読み込めない実行木も、状態が「読み込めない」の実行木として同じ形で返す。
    /// 事実から実行木を導けないとき、読み戻せない事実を含む実行木の所属も読めないとき、
    /// 記録を読めないとき、記録先を使えないときは、技術的な失敗で失敗する。
    async fn find(
        &self,
        id: &ExecutionTreeId,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError>;

    /// NodeExecution `node_execution_id` が属する実行木の ID を返す。見つからないときは None。
    ///
    /// 記録を読めないとき、記録先を使えないとき、記録された実行木の ID が実行木の ID の形でない
    /// （記録が壊れている）ときは、技術的な失敗で失敗する。
    async fn find_tree_id_of_node(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<ExecutionTreeId>, WorkflowError>;

    /// 版が `expected` の実行木 `id` に、事実 `facts` をまとめて追記し、追記した後の版を返す。
    ///
    /// 全部を記録するか、どれも記録しない。実行木の版が `expected` でなければ、何も記録せず
    /// `WorkflowError::Conflict`（`execution '<id>' changed before commit`）で失敗する。
    async fn append(
        &self,
        id: &ExecutionTreeId,
        expected: ExecutionTreeRevision,
        facts: &[PendingNodeFact],
    ) -> Result<ExecutionTreeRevision, WorkflowError>;
}

/// 実行木のアーカイブと復元を記録し、その対象を読む。
///
/// 最初の事実が持つ所属の情報を読めない実行木は、どのメソッドも対象にしない。
/// 一覧は返さず、ID を指定した読み取りと操作は `WorkflowError::NotFound` を返す。
#[async_trait::async_trait]
pub trait ExecutionTreeArchiveRepository: Send + Sync {
    async fn location(
        &self,
        execution_id: &str,
    ) -> Result<ExecutionTreeArchiveCandidate, WorkflowError>;
    fn worktree_identity(&self, path: &str) -> Result<String, WorkflowError>;
    async fn worktree_target_page(
        &self,
        worktree_path: &str,
        after: Option<&str>,
    ) -> Result<Vec<ExecutionTreeArchiveCandidate>, WorkflowError>;
    async fn candidate_page(
        &self,
        after: Option<&str>,
    ) -> Result<Vec<ExecutionTreeArchiveCandidate>, WorkflowError>;
    async fn record_repository_root(
        &self,
        execution_id: &str,
        repository_root: &str,
        timestamp: f64,
    ) -> Result<(), WorkflowError>;
    /// 実行木をアーカイブする。完了していない実行木、完了した実行木、読み込めない実行木を、
    /// 同じメソッドでアーカイブする。アーカイブ済みの実行木では、何も記録しない。
    async fn archive(
        &self,
        execution_id: &ExecutionTreeId,
        archived_at: f64,
    ) -> Result<(), WorkflowError>;
    async fn restore(
        &self,
        execution_id: &ExecutionTreeId,
        restored_at: f64,
    ) -> Result<(), WorkflowError>;
}

/// Node が出した Artifact を取得する。
#[async_trait::async_trait]
pub trait NodeArtifactRepository: Send + Sync {
    /// 実行木 `tree` で、表示名 `display_name` の Node が最後に出した Artifact を返す。
    ///
    /// 表示名から定義の ID への解決と、最後の Artifact の選択は、
    /// `artifact_query::latest_artifact_by_display_name` の規則で決める。
    /// 定義はあるが Artifact がまだ無いときは None を返す。
    /// 取得の失敗は、`artifact_query::latest_artifact_by_display_name` が返す失敗をそのまま返す。
    async fn latest_by_display_name(
        &self,
        tree: &ExecutionTreeId,
        display_name: &str,
    ) -> Result<Option<crate::domain::workflow::Artifact>, WorkflowError>;

    /// NodeExecution `node_execution_id` が最後に出した Artifact を返す。
    ///
    /// Artifact がまだ無いときは None を返す。
    async fn latest_by_node_execution(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<crate::domain::workflow::Artifact>, WorkflowError>;
}

/// workflow 定義を取得し、Entity が認めた変更を保存する。
#[async_trait::async_trait]
pub trait WorkflowDefinitionRepository: Send + Sync {
    /// 指定された定義を取得し、存在しなければ失敗を返す。
    fn get(&self, file_stem: &str) -> Result<WorkflowDefinition, WorkflowError>;
    /// 指定があれば元の定義を取得する。
    fn find(&self, file_stem: Option<&str>) -> Result<Option<WorkflowDefinition>, WorkflowError>;
    /// 名前 `name` を宣言した定義の内容を返す。builtin の定義も探す。
    ///
    /// 該当する定義が無いとき、同じ名前を宣言した定義が複数あるときは失敗する。
    async fn get_content_by_name(
        &self,
        name: &WorkflowDefinitionName,
    ) -> Result<WorkflowDefinitionContent, WorkflowError>;
}

/// Facet を取得し、Entity が認めた変更を保存する。
pub trait FacetRepository: Send + Sync {
    /// 指定された Facet を取得する。
    fn get(&self, kind: FacetKind, key: &str) -> Result<Facet, WorkflowError>;
}

/// 起動時に続きを進める実行木を列挙する。
#[async_trait::async_trait]
pub trait WorkflowStartupRepository: Send + Sync {
    /// 続きを進める候補の実行木の ID を返す。
    ///
    /// 最初の事実が持つ所属の情報を読めない実行木は返さない。
    async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError>;
}
