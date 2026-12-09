use crate::common::retry::{bounded, RetryBackoff};
use crate::domain::workflow::repository::WorkflowStartupRepository;
use crate::domain::workflow::WorkflowError;
use crate::usecase::failure::{attempt_timeout, FailureKey, ATTEMPT_LIMIT};
use crate::usecase::retry::Retrying;
use crate::usecase::workflow::execution_progress::ExecutionProgressUsecase;
use std::sync::Arc;

pub struct WorkflowStartupUsecase {
    repository: Arc<dyn WorkflowStartupRepository>,
    progress: ExecutionProgressUsecase,
}

impl WorkflowStartupUsecase {
    pub fn new(
        repository: Arc<dyn WorkflowStartupRepository>,
        progress: ExecutionProgressUsecase,
    ) -> Self {
        Self {
            repository,
            progress,
        }
    }

    /// サーバの起動時に、記録された実行木の続きを進める。
    ///
    /// 実行木の ID の一覧を、key なしで再試行しながら読む。読めなければその失敗を返し、
    /// どの実行木も進めない。読めた実行木は、key `workflow_recovery` と実行木の ID で
    /// 再試行しながら並行に進め、全部を試してから最初の失敗を返す。
    /// 1 回の試行が期限を超えると、技術的な失敗として扱う。
    pub async fn recover(&self, retrying: &Retrying) -> Result<(), WorkflowError> {
        let tree_ids = retrying
            .restart(None, RetryBackoff::RECOVERY, |_| {
                bounded(ATTEMPT_LIMIT, expired, self.list_tree_ids())
            })
            .await?;
        let results =
            futures_util::future::join_all(tree_ids.into_iter().map(|tree_id| async move {
                retrying
                    .restart(
                        FailureKey::new("workflow_recovery", &tree_id),
                        RetryBackoff::RECOVERY,
                        |_| bounded(ATTEMPT_LIMIT, expired, self.recover_tree(&tree_id)),
                    )
                    .await
            }))
            .await;
        results.into_iter().collect()
    }

    async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError> {
        self.repository.list_tree_ids().await
    }

    /// 起動時に、1 本の実行木の続きを進める。
    ///
    /// 進める対象でない実行木は進めず、成功を返す。完了した実行木、アーカイブされた実行木、
    /// 読み込めない実行木は、進める対象ではない。失敗はそのまま返す。
    async fn recover_tree(&self, tree_id: &str) -> Result<(), WorkflowError> {
        self.progress.continue_execution_tree(tree_id).await
    }
}

fn expired() -> WorkflowError {
    WorkflowError::Technical(crate::domain::failure::StorageFailure::from(attempt_timeout()).into())
}

#[cfg(test)]
#[path = "startup_test.rs"]
mod startup_tests;
