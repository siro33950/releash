//! Persistence ports for workflow.
//!
//! Implementations live in `adaptor/gateway/workflow/`; durable execution reads
//! are provided by the canonical workspace query port.

use crate::domain::workflow::value_objects::{ExecutionTreeId, FacetKind};
use crate::domain::workflow::{Facet, WorkflowDefinition, WorkflowError};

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

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionTreeArchiveTarget {
    pub execution_id: String,
    pub worktree_path: String,
    pub workspace_identity: String,
    pub repository_root: Option<String>,
    pub status: crate::domain::workflow::ExecutionStatus,
}

/// 実行木のアーカイブと復元を記録し、その対象を読む。
///
/// 最初の事実が持つ所属の情報を読めない実行木は、どのメソッドも対象にしない。
/// 一覧は返さず、ID を指定した読み取りと操作は `WorkflowError::NotFound` を返す。
/// 保存された行を読む実装は、この実行木を見つけたとき、ログに
/// `execution tree <id> is unreadable: ownership unreadable` の行を書く。`<id>` は実行木の ID である。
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
    /// アーカイブと復元の対象を読む。読み込めない実行木は、`status` が
    /// `ExecutionStatus::Unreadable` の対象になる。
    async fn target(&self, execution_id: &str)
        -> Result<ExecutionTreeArchiveTarget, WorkflowError>;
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

/// workflow 定義を取得し、Entity が認めた変更を保存する。
pub trait WorkflowDefinitionRepository: Send + Sync {
    /// 指定された定義を取得し、存在しなければ失敗を返す。
    fn get(&self, file_stem: &str) -> Result<WorkflowDefinition, WorkflowError>;
    /// 指定があれば元の定義を取得する。
    fn find(&self, file_stem: Option<&str>) -> Result<Option<WorkflowDefinition>, WorkflowError>;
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
