use std::sync::Arc;

use crate::domain::workflow::{Artifact, ExecutionTreeId, NodeArtifactRepository, WorkflowError};

#[derive(Clone)]
pub struct WorkflowOutputUsecase {
    artifacts: Arc<dyn NodeArtifactRepository>,
}

impl WorkflowOutputUsecase {
    pub fn new(artifacts: Arc<dyn NodeArtifactRepository>) -> Self {
        Self { artifacts }
    }

    /// 表示名 `node_name` の Node が最後に出した Artifact を返す。Artifact がまだ無いときは None を返す。
    pub async fn get_output(
        &self,
        execution_id: &str,
        node_name: &str,
    ) -> Result<Option<Artifact>, WorkflowError> {
        let tree = ExecutionTreeId::new(execution_id.to_string())?;
        self.artifacts
            .latest_by_display_name(&tree, node_name)
            .await
    }

    /// NodeExecution `node_execution_id` が最後に出した Artifact を返す。Artifact がまだ無いときは None を返す。
    ///
    /// 空か空白だけの ID の NodeExecution は無いので、None を返す。
    pub async fn get_node_execution_output(
        &self,
        node_execution_id: &str,
    ) -> Result<Option<Artifact>, WorkflowError> {
        let Ok(node_execution_id) =
            crate::domain::workflow::NodeExecutionId::new(node_execution_id.to_string())
        else {
            return Ok(None);
        };
        self.artifacts
            .latest_by_node_execution(&node_execution_id)
            .await
    }
}

#[cfg(test)]
#[path = "output_test.rs"]
pub(crate) mod output_tests;
