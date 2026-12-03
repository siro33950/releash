use crate::domain::workflow::repository::WorkflowStartupRepository;
use crate::domain::workflow::WorkflowError;
use std::sync::Arc;

#[async_trait::async_trait]
pub trait WorkflowStartupGateway: Send + Sync {
    fn current_timestamp(&self) -> f64;
    /// 実行木の、途切れた続きを進める。
    ///
    /// 進める対象でない実行木は進めず、成功を返す。完了した実行木、アーカイブされた実行木、
    /// 読み込めない実行木は、進める対象ではない。
    async fn reconcile_tree(&self, tree_id: &str, timestamp: f64) -> Result<(), WorkflowError>;
}

pub struct WorkflowStartupUsecase {
    repository: Arc<dyn WorkflowStartupRepository>,
    runtime: Arc<dyn WorkflowStartupGateway>,
}

impl WorkflowStartupUsecase {
    pub fn new(
        repository: Arc<dyn WorkflowStartupRepository>,
        runtime: Arc<dyn WorkflowStartupGateway>,
    ) -> Self {
        Self {
            repository,
            runtime,
        }
    }

    pub(crate) async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError> {
        self.repository.list_tree_ids().await
    }

    /// 起動時に、1 本の実行木の続きを進める。
    pub(crate) async fn recover_tree(&self, tree_id: &str) -> Result<(), WorkflowError> {
        self.runtime
            .reconcile_tree(tree_id, self.runtime.current_timestamp())
            .await
    }
}

#[cfg(test)]
#[path = "startup_test.rs"]
mod startup_tests;
