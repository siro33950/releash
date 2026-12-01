use super::fact_log;
use crate::adaptor::gateway::local_event_store::LocalEventStore;
use crate::domain::workflow::repository::WorkflowStartupRepository;
use crate::domain::workflow::WorkflowError;
use std::sync::Arc;

pub struct StoredWorkflowStartupRepository(pub Arc<LocalEventStore>);

pub struct HostWorkflowStartup {
    pub host: Arc<super::workflow_host::WorkflowRuntimeHost>,
    pub app: super::workflow_host::WorkflowRuntimeDependencies,
}

#[async_trait::async_trait]
impl crate::usecase::workflow::startup::WorkflowStartupGateway for HostWorkflowStartup {
    fn current_timestamp(&self) -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |duration| duration.as_secs_f64())
    }

    async fn reconcile_tree(&self, tree_id: &str, timestamp: f64) -> Result<(), WorkflowError> {
        self.host
            .reconcile_tree(&self.app, tree_id, timestamp)
            .await
            .map_err(|error| match error {
                crate::usecase::workflow::runtime_error::WorkflowRuntimeError::Conflict(reason) => {
                    WorkflowError::Conflict(reason)
                }
                error => {
                    let message = error.to_string();
                    WorkflowError::storage(error, message)
                }
            })
    }
}

#[async_trait::async_trait]
impl WorkflowStartupRepository for StoredWorkflowStartupRepository {
    async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError> {
        fact_log::list_tree_ids(&fact_log::FactLogReadBackend::Live(self.0.clone()), None)
            .await
            .map_err(WorkflowError::from)
    }
}
