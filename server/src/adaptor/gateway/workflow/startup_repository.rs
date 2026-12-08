use super::fact_log;
use crate::adaptor::gateway::local_event_store::LocalEventStore;
use crate::domain::workflow::repository::WorkflowStartupRepository;
use crate::domain::workflow::WorkflowError;
use std::sync::Arc;

pub struct StoredWorkflowStartupRepository(pub Arc<LocalEventStore>);

#[async_trait::async_trait]
impl WorkflowStartupRepository for StoredWorkflowStartupRepository {
    async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError> {
        fact_log::list_tree_ids(&fact_log::FactLogReadBackend::Live(self.0.clone()), None)
            .await
            .map_err(WorkflowError::from)
    }
}
