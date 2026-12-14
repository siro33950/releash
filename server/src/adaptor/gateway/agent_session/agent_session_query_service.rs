use std::sync::Arc;

use super::session_facts::{
    locate_session, read_session_context, read_session_records, SessionLocation,
};
use crate::adaptor::gateway::local_event_store::LocalEventStore;
use crate::adaptor::gateway::workflow::fact_log::FactLogReadBackend;
use crate::domain::agent_session::aggregates::{
    derive_agent_session_operations, AgentSessionLifecycle, AgentSessionOperations,
};
use crate::domain::agent_session::services::{SessionExecutionContext, TreeSessionFacts};
use crate::usecase::agent_session::{
    AgentSessionItemDto, AgentSessionLifecycleDto, AgentSessionOperationsDto,
    AgentSessionQueryError, AgentSessionQueryService, AgentSessionTreeLocationDto,
};

/// 統一 Node 事実ログから session を読む query service。
///
/// 一覧は Session の起動として作られた実行木を対象にする。workflow の実行として
/// 作られた木の session は実行木の view（workspace_tree）で観測する。
pub struct LocalAgentSessionQueryService {
    backend: FactLogReadBackend,
}

impl LocalAgentSessionQueryService {
    pub fn new(store: Arc<LocalEventStore>) -> Self {
        Self {
            backend: FactLogReadBackend::Live(store),
        }
    }

    async fn get_derived_from(
        backend: &FactLogReadBackend,
        agent_session_id: &str,
    ) -> Result<Option<AgentSessionItemDto>, AgentSessionQueryError> {
        if agent_session_id.trim().is_empty() {
            return Err(AgentSessionQueryError::InvalidRequest);
        }
        let Some(location) = locate_session(backend, agent_session_id)
            .await
            .map_err(AgentSessionQueryError::from)?
        else {
            return Ok(None);
        };
        let records = read_session_records(backend, &location).await?;
        let facts = super::session_facts::session_facts(&location.tree_id, &records)?;
        let Some(current) =
            super::session_facts::current_session_attachment(&facts, &records, agent_session_id)
        else {
            return Ok(None);
        };
        let context =
            read_session_context(backend, &SessionLocation::from_meta(&current.meta)).await?;
        Ok(Some(agent_session_item_from_facts(
            agent_session_id,
            &facts,
            &context,
        )?))
    }
}

#[async_trait::async_trait]
impl AgentSessionQueryService for LocalAgentSessionQueryService {
    async fn get(
        &self,
        agent_session_id: &str,
    ) -> Result<Option<AgentSessionItemDto>, AgentSessionQueryError> {
        Self::get_derived_from(&self.backend, agent_session_id).await
    }
}

fn agent_session_item_from_facts(
    session_id: &str,
    facts: &TreeSessionFacts,
    context: &SessionExecutionContext,
) -> Result<AgentSessionItemDto, AgentSessionQueryError> {
    let derived = facts
        .session_fields(session_id, context)
        .map_err(|_| AgentSessionQueryError::Corrupt)?;
    let view = derived.session_facts();
    let operations: AgentSessionOperations = derive_agent_session_operations(
        derived.tree_location().launched_as(),
        derived.lifecycle() == AgentSessionLifecycle::Archived,
    );
    Ok(AgentSessionItemDto {
        id: session_id.to_string(),
        workspace_identity: derived.workspace_identity().to_owned(),
        worktree_path: derived.worktree_path().to_owned(),
        workspace_worktree_path: context.workspace_worktree_path().to_owned(),
        provider: derived.provider().into(),
        tree_location: AgentSessionTreeLocationDto {
            tree_id: derived.tree_location().tree_id().to_string(),
            node_execution_id: derived.tree_location().node_execution_id().to_string(),
        },
        lifecycle: match derived.lifecycle() {
            AgentSessionLifecycle::Open => AgentSessionLifecycleDto::Open,
            AgentSessionLifecycle::Paused => AgentSessionLifecycleDto::Paused,
            AgentSessionLifecycle::Archived => AgentSessionLifecycleDto::Archived,
        },
        provider_session_id: view.provider_session_id().map(str::to_owned),
        transcript_ref: view.transcript_ref().map(str::to_owned),
        operations: AgentSessionOperationsDto {
            can_archive: operations.can_archive,
            can_restore: operations.can_restore,
            can_delete: operations.can_delete,
        },
        terminal_presence: None,
    })
}
