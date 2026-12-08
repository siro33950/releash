use std::sync::Arc;

use crate::adaptor::gateway::local_event_store::LocalEventStore;
use crate::adaptor::gateway::workflow::fact_log::{self, FactLogReadBackend};
use crate::domain::workflow::{ExecutionTreeId, WorkflowError};

/// 事実ログ（node_events）から Node が出した Artifact を読む。
#[derive(Clone)]
pub struct WorkflowExecutionProjectionLogRepository {
    backend: FactLogReadBackend,
}

impl WorkflowExecutionProjectionLogRepository {
    pub fn new(store: Arc<LocalEventStore>) -> Self {
        Self {
            backend: FactLogReadBackend::Live(store),
        }
    }
}

#[async_trait::async_trait]
impl crate::domain::workflow::NodeArtifactRepository for WorkflowExecutionProjectionLogRepository {
    async fn latest_by_display_name(
        &self,
        tree: &ExecutionTreeId,
        display_name: &str,
    ) -> Result<Option<crate::domain::workflow::Artifact>, WorkflowError> {
        let records = fact_log::read_tree_records_from(&self.backend, tree.as_str())
            .await
            .map_err(WorkflowError::from)?;
        crate::domain::workflow::services::artifact_query::latest_artifact_by_display_name(
            tree.as_str(),
            &records,
            display_name,
        )
    }

    async fn latest_by_node_execution(
        &self,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<Option<crate::domain::workflow::Artifact>, WorkflowError> {
        use crate::domain::workflow::{Artifact, NodeFact};
        let record = fact_log::read_latest_record_for_node_with_event_types(
            &self.backend,
            node_execution_id.as_str(),
            &["artifact_produced"],
        )
        .await
        .map_err(WorkflowError::from)?;
        let Some(record) = record else {
            return Ok(None);
        };
        let NodeFact::ArtifactProduced(artifact) = record.fact else {
            return Err(WorkflowError::CorruptStoredState(
                "Expected ArtifactProduced fact".into(),
            ));
        };
        let timestamp = record.timestamp_ms as f64 / 1000.0;
        Ok(Some(Artifact {
            node_name: record.meta.node_name,
            contract: artifact.contract,
            value: artifact.value,
            produced_at: timestamp,
            request_id: artifact.request_id,
            submitted_at: Some(timestamp),
        }))
    }
}
