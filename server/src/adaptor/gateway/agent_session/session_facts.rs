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
    read_context(backend, location, false).await
}

pub(super) async fn read_launch_context(
    backend: &FactLogReadBackend,
    location: &SessionLocation,
) -> Result<SessionExecutionContext, SessionContextReadError> {
    read_context(backend, location, true).await
}

async fn read_context(
    backend: &FactLogReadBackend,
    location: &SessionLocation,
    launch: bool,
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
    if location.parent_id.is_none() && !launch {
        return session_context_from_row(&row, location);
    }
    let root = session_root_context(&row)?;
    let (definition_id, source_id) = if location.parent_id.is_none() {
        let id = root_entry(&root)?;
        (id.to_owned(), id.to_owned())
    } else {
        let meta = location.meta();
        backend
            .run_indexed(move |connection| {
                crate::adaptor::gateway::workflow::stored_definition::session_definition_ids(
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
            .ok_or_else(|| {
                SessionContextReadError::Corrupt("session definition is missing".into())
            })?
    };
    let system = if launch {
        backend
            .started_system_prompt(&root, &location.tree_id, &source_id)
            .await
            .map_err(|error| match error {
                fact_log::FactReadError::Corrupt(message) => {
                    SessionContextReadError::Corrupt(message)
                }
                fact_log::FactReadError::Query(error) => SessionContextReadError::Read(error),
            })?
    } else {
        None
    };
    session_context(&root, location, &definition_id, &source_id, system)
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
    let id = root_entry(&root)?;
    session_context(&root, location, id, id, None)
}

fn root_entry(
    root: &crate::adaptor::gateway::workflow::stored_definition::TreeRootContext,
) -> Result<&str, SessionContextReadError> {
    root.definition["entry"].as_str().ok_or_else(|| {
        SessionContextReadError::Corrupt("session root definition is missing".into())
    })
}

fn session_context(
    root: &crate::adaptor::gateway::workflow::stored_definition::TreeRootContext,
    location: &SessionLocation,
    definition_id: &str,
    source_id: &str,
    system: Option<String>,
) -> Result<SessionExecutionContext, SessionContextReadError> {
    let (provider, launch_options) = session_launch_definition(root, source_id, system)?;
    Ok(SessionExecutionContext::new(
        location.tree_id.clone(),
        session_definition_id(definition_id)?,
        root.header.workspace_identity.clone(),
        root.header.worktree_path.clone(),
        root.header.launched_as,
        provider,
        launch_options,
    ))
}

fn session_definition_id(
    definition_id: &str,
) -> Result<crate::domain::workflow::NodeDefinitionId, SessionContextReadError> {
    crate::domain::workflow::NodeDefinitionId::new(definition_id)
        .map_err(|error| SessionContextReadError::Corrupt(error.to_string()))
}

fn session_launch_definition(
    root: &crate::adaptor::gateway::workflow::stored_definition::TreeRootContext,
    definition_id: &str,
    system: Option<String>,
) -> Result<
    (
        crate::domain::provider_lifecycle::ProviderKind,
        crate::domain::agent_session::ProviderLaunchOptions,
    ),
    SessionContextReadError,
> {
    let session = root
        .node(definition_id)
        .and_then(|node| node.get("kind"))
        .and_then(|node| node.get("session"))
        .ok_or_else(|| {
            SessionContextReadError::Corrupt("session provider is unavailable".into())
        })?;
    let provider = match session.get("provider").and_then(serde_json::Value::as_str) {
        None => {
            return Err(SessionContextReadError::Corrupt(
                "session provider is unavailable".into(),
            ))
        }
        Some("claude") => crate::domain::provider_lifecycle::ProviderKind::Claude,
        Some("codex") => crate::domain::provider_lifecycle::ProviderKind::Codex,
        _ => {
            return Err(SessionContextReadError::Corrupt(
                "session provider is unsupported".into(),
            ))
        }
    };
    Ok((
        provider,
        crate::domain::agent_session::ProviderLaunchOptions::new(
            serde_json::from_value(session["model"].clone())
                .map_err(|error| SessionContextReadError::Corrupt(error.to_string()))?,
            serde_json::from_value(session["permission"].clone())
                .map_err(|error| SessionContextReadError::Corrupt(error.to_string()))?,
            system,
        ),
    ))
}

pub async fn read_session_records(
    backend: &FactLogReadBackend,
    location: &SessionLocation,
) -> Result<Vec<NodeFactRecord>, fact_log::FactReadError> {
    read_tree_session_records(
        backend,
        &location.tree_id,
        location.node_execution_id.to_string(),
    )
    .await
}

pub(super) async fn read_tree_session_records(
    backend: &FactLogReadBackend,
    tree_id: &str,
    node_id: String,
) -> Result<Vec<NodeFactRecord>, fact_log::FactReadError> {
    let tree_id = tree_id.to_owned();
    let rows = backend
        .run_indexed(move |connection| {
            crate::adaptor::gateway::local_event_store::node_events::session_rows(
                connection, &tree_id, &node_id,
            )
            .map_err(|error| {
                crate::adaptor::gateway::local_event_store::reader::storage_unavailable(&error)
            })
        })
        .await?;
    decode_session_rows(rows)
}

pub(super) fn current_session_attachment<'a>(
    facts: &crate::domain::agent_session::services::TreeSessionFacts,
    records: &'a [NodeFactRecord],
    session_id: &str,
) -> Option<&'a NodeFactRecord> {
    let current = facts.connections().current_node(session_id)?;
    records.iter().rev().find(|record| {
        record.meta.node_execution_id == current
            && record.fact.connecting_session_id() == Some(session_id)
    })
}

pub(super) fn session_facts(
    tree_id: &str,
    records: &[NodeFactRecord],
) -> Result<crate::domain::agent_session::services::TreeSessionFacts, SessionContextReadError> {
    let mut facts = crate::domain::agent_session::services::TreeSessionFacts::new(tree_id);
    for record in records {
        facts.push(record).map_err(|error| {
            SessionContextReadError::Corrupt(format!("invalid Session facts: {error:?}"))
        })?;
    }
    Ok(facts)
}

pub(super) fn decode_session_rows(
    rows: Vec<crate::adaptor::gateway::local_event_store::node_events::NodeEventRow>,
) -> Result<Vec<NodeFactRecord>, fact_log::FactReadError> {
    let mut records = Vec::with_capacity(rows.len());
    for row in rows {
        if row.event_type == "started" {
            records.push(NodeFactRecord {
                meta: fact_log::node_meta_from_row(&row)?,
                seq: row.seq,
                timestamp_ms: row.timestamp_ms,
                fact:
                    crate::adaptor::gateway::workflow::stored_definition::decode_terminal_started(
                        &row.detail,
                    )?,
            });
        } else if let Some(record) = fact_log::record_from_row(&row)? {
            records.push(record);
        }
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

/// Session の事実を読み始めるために、接続の索引の末尾を引く。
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
