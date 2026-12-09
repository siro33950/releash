use crate::adaptor::gateway::workflow::fact_log::{self, FactLogReadBackend};
use crate::domain::agent_session::repository::AgentSessionRepositoryError;
use crate::domain::agent_session::services::SessionExecutionContext;
use crate::domain::local_event::LocalEventQueryError;
use crate::domain::workflow::NodeFactRecord;
use crate::domain::workflow::{NodeFactMeta, NodeKindName};
use crate::usecase::agent_session::AgentSessionQueryError;

#[derive(Debug)]
pub enum SessionContextReadError {
    Read(LocalEventQueryError),
    Corrupt(String),
}

impl From<crate::adaptor::gateway::workflow::worktree_context::WorktreeContextReadError>
    for SessionContextReadError
{
    fn from(
        error: crate::adaptor::gateway::workflow::worktree_context::WorktreeContextReadError,
    ) -> Self {
        use crate::adaptor::gateway::workflow::worktree_context::WorktreeContextReadError;
        match error {
            WorktreeContextReadError::Read(error) => Self::Read(error),
            WorktreeContextReadError::Corrupt(reason) => Self::Corrupt(reason),
        }
    }
}

impl std::fmt::Display for SessionContextReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(error) => write!(f, "session context read failed: {error}"),
            Self::Corrupt(reason) => f.write_str(reason),
        }
    }
}

impl From<SessionContextReadError> for AgentSessionRepositoryError {
    fn from(error: SessionContextReadError) -> Self {
        match error {
            SessionContextReadError::Corrupt(_) => Self::Corrupt,
            SessionContextReadError::Read(error) => error.into(),
        }
    }
}

impl From<SessionContextReadError> for AgentSessionQueryError {
    fn from(error: SessionContextReadError) -> Self {
        match error {
            SessionContextReadError::Corrupt(_) => Self::Corrupt,
            SessionContextReadError::Read(error) => error.into(),
        }
    }
}

pub async fn read_session_context(
    backend: &FactLogReadBackend,
    location: &SessionLocation,
) -> Result<SessionExecutionContext, SessionContextReadError> {
    let tree_id = location.tree_id.clone();
    let row = backend
        .run_indexed(move |connection| {
            crate::adaptor::gateway::local_event_store::node_events::first_row_of_tree(
                connection, &tree_id,
            )
            .map_err(|error| {
                crate::adaptor::gateway::local_event_store::reader::storage_unavailable(&error)
            })
        })
        .await
        .map_err(SessionContextReadError::Read)?
        .ok_or_else(|| SessionContextReadError::Corrupt("session tree root is missing".into()))?;
    session_context_from_stored_row(backend, &row, location).await
}

async fn session_context_from_stored_row(
    backend: &FactLogReadBackend,
    row: &crate::adaptor::gateway::local_event_store::node_events::NodeEventRow,
    location: &SessionLocation,
) -> Result<SessionExecutionContext, SessionContextReadError> {
    let root_meta = fact_log::node_meta_from_row(row).map_err(SessionContextReadError::Corrupt)?;
    if location.parent_id.is_none() {
        return session_context_from_row(row, location);
    }
    let root = session_root_context(row)?;
    let meta = location.meta();
    let definition_id = backend
        .run_indexed(move |connection| {
            crate::adaptor::gateway::workflow::stored_definition::source_definition_id(
                connection,
                &meta.tree_id,
                meta.node_execution_id.as_str(),
            )
            .map_err(|error| {
                crate::adaptor::gateway::local_event_store::reader::storage_unavailable(&error)
            })
        })
        .await
        .map_err(SessionContextReadError::Read)?
        .ok_or_else(|| SessionContextReadError::Corrupt("session definition is missing".into()))?;
    let mut context = session_context(&root, location, &definition_id)?;
    context.worktree_path =
        crate::adaptor::gateway::workflow::worktree_context::execution_worktree_path(
            backend,
            location.meta(),
            root_meta,
            root,
        )
        .await?;
    Ok(context)
}

fn session_root_context(
    row: &crate::adaptor::gateway::local_event_store::node_events::NodeEventRow,
) -> Result<
    crate::adaptor::gateway::workflow::stored_definition::TreeRootContext,
    SessionContextReadError,
> {
    crate::adaptor::gateway::workflow::stored_definition::read_tree_context(&row.detail)
        .map_err(SessionContextReadError::Corrupt)?
        .ok_or_else(|| {
            SessionContextReadError::Corrupt("session tree root metadata is missing".into())
        })
}

pub(crate) fn session_context_from_row(
    row: &crate::adaptor::gateway::local_event_store::node_events::NodeEventRow,
    location: &SessionLocation,
) -> Result<SessionExecutionContext, SessionContextReadError> {
    let root = session_root_context(row)?;
    let definition_id = root
        .definition
        .get("entry")
        .and_then(|id| id.as_str())
        .ok_or_else(|| {
            SessionContextReadError::Corrupt("session root definition is missing".into())
        })?;
    session_context(&root, location, definition_id)
}

fn session_context(
    root: &crate::adaptor::gateway::workflow::stored_definition::TreeRootContext,
    location: &SessionLocation,
    definition_id: &str,
) -> Result<SessionExecutionContext, SessionContextReadError> {
    let provider = root
        .node(definition_id)
        .and_then(|node| node.get("kind"))
        .and_then(|node| node.get("session"))
        .and_then(|session| session.get("provider"))
        .ok_or_else(|| {
            SessionContextReadError::Corrupt("session provider is unavailable".into())
        })?;
    let provider = match provider.as_str() {
        Some("claude") => crate::domain::provider_lifecycle::ProviderKind::Claude,
        Some("codex") => crate::domain::provider_lifecycle::ProviderKind::Codex,
        _ => {
            return Err(SessionContextReadError::Corrupt(
                "session provider is unsupported".into(),
            ))
        }
    };
    let worktree_path =
        crate::adaptor::gateway::workflow::worktree_context::root_execution_worktree_path(
            &location.meta(),
            root,
            definition_id,
        )?;
    Ok(SessionExecutionContext {
        workspace_identity: root.header.workspace_identity.clone(),
        workspace_worktree_path: root.header.worktree_path.clone(),
        worktree_path,
        launched_as: root.header.launched_as,
        provider,
    })
}

pub async fn read_session_records(
    backend: &FactLogReadBackend,
    location: &SessionLocation,
) -> Result<Vec<NodeFactRecord>, fact_log::FactReadError> {
    let tree_id = location.tree_id.clone();
    let node_id = location.node_execution_id.to_string();
    let rows = backend
        .run_indexed(move |connection| {
            crate::adaptor::gateway::local_event_store::node_events::read_node(
                connection, &tree_id, &node_id,
            )
            .map_err(|error| {
                crate::adaptor::gateway::local_event_store::reader::storage_unavailable(&error)
            })
        })
        .await
        .map_err(fact_log::FactReadError::Query)?;
    let mut records = rows
        .iter()
        .filter(|row| row.event_type != "started")
        .filter_map(|row| fact_log::record_from_row(row).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    if location.parent_id.is_some() {
        records.extend(fact_log::read_tree_archive_records(backend, &location.tree_id).await?);
        records.sort_by_key(|record| record.seq);
    }
    Ok(records)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLocation {
    pub tree_id: String,
    pub node_execution_id: crate::domain::workflow::NodeExecutionId,
    pub parent_id: Option<crate::domain::workflow::NodeExecutionId>,
    pub node_name: String,
    pub attempt: u32,
}

impl SessionLocation {
    pub(crate) fn from_meta(meta: &NodeFactMeta) -> Self {
        Self {
            tree_id: meta.tree_id.clone(),
            node_execution_id: meta.node_execution_id.clone(),
            parent_id: meta.parent_id.clone(),
            node_name: meta.node_name.clone(),
            attempt: meta.attempt,
        }
    }

    pub(crate) fn meta(&self) -> NodeFactMeta {
        NodeFactMeta {
            tree_id: self.tree_id.clone(),
            node_execution_id: self.node_execution_id.clone(),
            parent_id: self.parent_id.clone(),
            node_name: self.node_name.clone(),
            kind: NodeKindName::Session,
            attempt: self.attempt,
        }
    }
}

pub async fn locate_session(
    backend: &FactLogReadBackend,
    session_id: &str,
) -> Result<Option<SessionLocation>, fact_log::FactReadError> {
    let Some(record) = fact_log::find_session_attachment_record(backend, session_id).await? else {
        return Ok(None);
    };
    Ok(Some(SessionLocation::from_meta(&record.meta)))
}

impl From<fact_log::FactReadError> for AgentSessionRepositoryError {
    fn from(error: fact_log::FactReadError) -> Self {
        match error {
            fact_log::FactReadError::Query(error) => error.into(),
            fact_log::FactReadError::Corrupt(_) => Self::Corrupt,
        }
    }
}

impl From<fact_log::FactReadError> for AgentSessionQueryError {
    fn from(error: fact_log::FactReadError) -> Self {
        Self::Store(error.into())
    }
}

#[cfg(test)]
#[path = "session_facts_test.rs"]
mod session_facts_tests;
