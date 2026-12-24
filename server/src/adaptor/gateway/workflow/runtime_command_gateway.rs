use super::workflow_host::WorkflowRuntimeDependencies;
use std::sync::Arc;

use crate::adaptor::gateway::shared::storage_failure::workflow_storage_error;
use crate::domain::app_config::AppConfigRepository;
use crate::domain::workflow::WorkflowError;
use crate::usecase::git_usecase::GitUsecase;

#[derive(Clone)]
pub struct WorkflowRuntimeCommandGateway {
    app: WorkflowRuntimeDependencies,
    queue: Arc<crate::usecase::retry::Retrying>,
}

pub struct WorkflowRuntimeCommandGatewayDeps {
    pub session_tabs: crate::usecase::workspace_state::session_tabs::SessionTabsUsecase,
    pub node_processes: Arc<super::node_process::WorkflowNodeProcesses>,
    pub isolated_worktrees: Arc<dyn crate::domain::workflow::IsolatedWorktreeService>,
    pub git_usecase: Arc<GitUsecase>,
    pub app_config: Arc<dyn AppConfigRepository>,
    pub agent_session_launch: Arc<crate::usecase::agent_session::AgentSessionLaunchUsecase>,
    pub agent_session_initial_instruction:
        Arc<crate::usecase::agent_session::AgentSessionInitialInstructionUsecase>,
    pub agent_session_lifecycle: Arc<crate::usecase::agent_session::AgentSessionLifecycleUsecase>,
    pub provider_availability: Arc<dyn crate::domain::agent_session::ProviderAvailabilityReader>,
}

impl WorkflowRuntimeCommandGateway {
    pub fn new(
        app: WorkflowRuntimeDependencies,
        queue: Arc<crate::usecase::retry::Retrying>,
    ) -> Self {
        Self { app, queue }
    }
}

/// Node の定義の ID を採番する。
pub struct NodeDefinitionIds;

impl crate::domain::workflow::NodeDefinitionIdSource for NodeDefinitionIds {
    fn next_id(&self) -> crate::domain::workflow::NodeDefinitionId {
        crate::domain::workflow::NodeDefinitionId::new(uuid::Uuid::new_v4().to_string())
            .expect("UUID v4")
    }
}

/// 実行木を、記録した事実から導いて取得し、事実を追記する。
#[derive(Clone)]
pub struct ExecutionTreeFactRepository {
    store: Option<Arc<crate::adaptor::gateway::local_event_store::LocalEventStore>>,
}

impl ExecutionTreeFactRepository {
    pub fn new(
        store: Option<Arc<crate::adaptor::gateway::local_event_store::LocalEventStore>>,
    ) -> Self {
        Self { store }
    }

    fn store(
        &self,
    ) -> Result<&Arc<crate::adaptor::gateway::local_event_store::LocalEventStore>, WorkflowError>
    {
        self.store.as_ref().ok_or_else(|| {
            WorkflowError::technical("workflow SQLite event authority is not managed")
        })
    }
}

#[async_trait::async_trait]
impl crate::domain::workflow::ExecutionTreeRepository for ExecutionTreeFactRepository {
    fn next_id(&self) -> crate::domain::workflow::ExecutionTreeId {
        crate::domain::workflow::ExecutionTreeId::new(uuid::Uuid::new_v4().to_string())
            .expect("UUID v4")
    }

    async fn append_start(
        &self,
        start: &crate::domain::workflow::ExecutionTreeStart<'_>,
    ) -> Result<(), WorkflowError> {
        let mut rows = super::fact_log::pending_rows(start.facts())?.into_iter();
        let first = rows
            .next()
            .ok_or_else(|| WorkflowError::technical("missing workflow start fact"))?;
        let facets = start
            .facets()
            .contents()
            .iter()
            .map(|(path, body)| (path.as_str().to_owned(), body.clone()))
            .collect();
        let store = self.store()?;
        store
            .append_workflow_start(first.row, first.timestamp_ms, facets)
            .await
            .map_err(|error| {
                let message = format!("write workflow start failed: {error}");
                workflow_storage_error(error, message)
            })?;
        super::fact_log::append_pending_rows(store, rows.collect()).await
    }

    async fn find_started_facets<'a>(
        &self,
        tree: &'a crate::domain::workflow::entities::workflow_execution::ExecutionTree,
    ) -> Result<crate::domain::workflow::StartedFacets<'a>, WorkflowError> {
        use crate::adaptor::gateway::local_event_store::reader::storage_unavailable;
        use crate::domain::workflow::FacetPath;
        let id = tree.id.clone();
        let rows = self
            .store()?
            .submit_query(move |connection| {
                let mut query = connection
                    .prepare("SELECT path, body FROM started_facets WHERE tree_id = ?1")
                    .map_err(|error| storage_unavailable(&error))?;
                let rows = query
                    .query_map([id], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })
                    .map_err(|error| storage_unavailable(&error))?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|error| storage_unavailable(&error))
            })
            .await
            .map_err(|error| workflow_storage_error(error, "started facets read failed"))?;
        let mut contents = std::collections::BTreeMap::new();
        for (path, body) in rows {
            let path = FacetPath::new(path)
                .map_err(|_| WorkflowError::technical("invalid stored facet path"))?;
            contents.insert(path, body);
        }
        tree.started_facets(contents)
    }

    async fn find(
        &self,
        id: &crate::domain::workflow::ExecutionTreeId,
    ) -> Result<
        Option<(
            crate::domain::workflow::entities::workflow_execution::ExecutionTree,
            crate::domain::workflow::ExecutionTreeRevision,
        )>,
        WorkflowError,
    > {
        use crate::adaptor::gateway::local_event_store::node_events;
        let store = self.store()?;
        let tree_id = id.as_str().to_string();
        let rows = store
            .submit_query(move |connection| {
                node_events::read_tree(connection, &tree_id).map_err(|error| {
                    crate::adaptor::gateway::local_event_store::reader::storage_unavailable(&error)
                })
            })
            .await
            .map_err(|error| {
                let message = format!("tree read failed: {error:?}");
                workflow_storage_error(error, message)
            })?;
        let revision = crate::domain::workflow::ExecutionTreeRevision::new(
            rows.last().map_or(0, |row| row.seq),
        );
        let folded = match super::fact_log::records_from_tree_rows(&rows) {
            Ok(records) => crate::domain::workflow::services::fact_replay::fold_execution_tree(
                id.as_str(),
                &records,
            )
            .map_err(WorkflowError::CorruptStoredState)?,
            Err(reason) => Some(
                super::fact_log::unreadable_tree(&rows)
                    .ok_or(WorkflowError::CorruptStoredState(reason))?,
            ),
        };
        Ok(folded.map(|folded| (folded.aggregate, revision)))
    }

    async fn find_tree_id_of_node(
        &self,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<Option<crate::domain::workflow::ExecutionTreeId>, WorkflowError> {
        super::fact_log::FactLogReadBackend::Live(self.store()?.clone())
            .tree_id_for_node(node_execution_id.as_str())
            .await
            .map_err(WorkflowError::from)?
            .map(|id| {
                crate::domain::workflow::ExecutionTreeId::new(id.clone()).map_err(|_| {
                    WorkflowError::CorruptStoredState(format!("invalid execution_id: {id}"))
                })
            })
            .transpose()
    }

    async fn append(
        &self,
        id: &crate::domain::workflow::ExecutionTreeId,
        expected: crate::domain::workflow::ExecutionTreeRevision,
        facts: &[crate::domain::workflow::PendingNodeFact],
    ) -> Result<crate::domain::workflow::ExecutionTreeRevision, WorkflowError> {
        use crate::domain::local_event::CommitBatchError;
        let store = self.store()?;
        let head = expected.get();
        let rows = super::fact_log::pending_rows(facts).map_err(|error| {
            let message = error.to_string();
            workflow_storage_error(error, message)
        })?;
        let result = store
            .append_node_events_at_head(
                rows.iter()
                    .map(|row| (row.row.clone(), Some(row.timestamp_ms)))
                    .collect(),
                Some((id.as_str().into(), head)),
            )
            .await;
        match result {
            Err(CommitBatchError::AppendOutcomeUnknown) => {
                super::fact_log::resolve_unknown_append(store, rows, Some(head))
                    .await
                    .map_err(|error| {
                        let message = format!("control-plane commit readback failed: {error:?}");
                        workflow_storage_error(error, message)
                    })?
            }
            result => result,
        }
        .map(|sequences| {
            crate::domain::workflow::ExecutionTreeRevision::new(
                sequences.last().copied().unwrap_or(head),
            )
        })
        .map_err(|error| match error {
            CommitBatchError::TreeHeadConflict => {
                WorkflowError::Conflict(format!("execution '{id}' changed before commit"))
            }
            other => {
                let message = other.to_string();
                workflow_storage_error(other, message)
            }
        })
    }
}

/// NodeExecution の ID を採番する。
pub struct NodeExecutionIds;

impl crate::domain::workflow::NodeExecutionIdSource for NodeExecutionIds {
    fn next_id(&self) -> crate::domain::workflow::NodeExecutionId {
        crate::domain::workflow::NodeExecutionId::from_uuid_bits(uuid::Uuid::new_v4().as_u128())
    }
}

impl crate::domain::workflow::WorkflowClock for WorkflowRuntimeCommandGateway {
    fn now(&self) -> f64 {
        super::workflow_host::current_timestamp()
    }
}

impl crate::domain::workflow::SecretValueSource for WorkflowRuntimeCommandGateway {
    fn secret_values(&self) -> Vec<String> {
        super::secret_source::collect_configured_secret_values(&self.app)
    }
}

#[async_trait::async_trait]
impl crate::domain::provider_lifecycle::ProviderLifecycleEventRepository
    for WorkflowRuntimeCommandGateway
{
    async fn append(
        &self,
        events: Vec<crate::domain::provider_lifecycle::ScopedProviderLifecycleEvent>,
    ) -> Result<(), crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError> {
        super::event_log_writer::commit_provider_stop_for_app(&self.app, events)
            .await
            .map_err(|message| {
                crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError::Store(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Other,
                        message,
                    }
                    .into(),
                )
            })
    }

    async fn load_scope(
        &self,
        scope: &crate::domain::provider_lifecycle::ProviderLifecycleScope,
    ) -> Result<
        Vec<crate::domain::provider_lifecycle::ScopedProviderLifecycleEvent>,
        crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError,
    > {
        let store = self.app.store.clone().ok_or(
            crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError::StorageUnavailable,
        )?;
        let installation_id = store.installation_id().to_string();
        crate::adaptor::gateway::provider_lifecycle::event_repository_impl::LocalProviderLifecycleEventRepository::new(
            self.queue.clone(),
            store,
            installation_id,
        )
        .load_scope(scope)
        .await
    }
}

#[cfg(test)]
#[path = "runtime_command_gateway_test.rs"]
mod runtime_command_gateway_tests;
