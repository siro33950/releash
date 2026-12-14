//! 統一 Node 事実ログ（node_events）への gateway。
//!
//! 書き込み: domain が作った事実を行へ写して append する。実行木の完了は、
//! 同じ列の事実と原子的に記録する。
//! 読み出し: tree 単位の行列を [`NodeFactRecord`] へ復元し、状態導出は
//! domain の fold（`fact_replay`）に委ねる。

use crate::adaptor::gateway::workflow::fact_codec;
use std::sync::Arc;

use crate::adaptor::gateway::local_event_store::node_events::{
    self, NewNodeEventRow, NodeEventRow,
};
use crate::adaptor::gateway::local_event_store::read_only::LocalEventReadStore;
use crate::adaptor::gateway::local_event_store::LocalEventStore;
use crate::domain::local_event::LocalEventQueryError;
use crate::domain::workflow::{
    NodeFact, NodeFactMeta, NodeFactRecord, NodeKindName, PendingNodeFact,
};

#[derive(Debug, thiserror::Error)]
pub enum FactReadError {
    #[error(transparent)]
    Query(#[from] LocalEventQueryError),
    #[error("{0}")]
    Corrupt(String),
}
impl From<String> for FactReadError {
    fn from(message: String) -> Self {
        Self::Corrupt(message)
    }
}
impl From<FactReadError> for LocalEventQueryError {
    fn from(error: FactReadError) -> Self {
        match error {
            FactReadError::Query(error) => error,
            FactReadError::Corrupt(reason) => {
                let correlation_id = uuid::Uuid::new_v4().to_string();
                log::error!("Workflow fact read failed [{correlation_id}]: {reason}");
                Self::Corrupt { correlation_id }
            }
        }
    }
}
impl From<FactReadError> for crate::domain::workflow::WorkflowError {
    fn from(error: FactReadError) -> Self {
        match error {
            FactReadError::Query(error) => {
                Self::Technical(crate::domain::failure::StorageFailure::from(error).into())
            }
            FactReadError::Corrupt(message) => Self::CorruptStoredState(message),
        }
    }
}

fn kind_column(kind: NodeKindName) -> &'static str {
    match kind {
        NodeKindName::Session => "session",
        NodeKindName::Command => "command",
        NodeKindName::Fanout => "fanout",
        NodeKindName::Sequence => "sequence",
    }
}

fn kind_from_column(value: &str) -> Result<NodeKindName, String> {
    match value {
        "session" => Ok(NodeKindName::Session),
        "command" => Ok(NodeKindName::Command),
        "fanout" => Ok(NodeKindName::Fanout),
        "sequence" => Ok(NodeKindName::Sequence),
        other => Err(format!("unknown node kind column value: {other}")),
    }
}

/// 追記待ちの1事実行（時刻つき）。
#[derive(Debug, Clone, PartialEq)]
pub struct PendingFactRow {
    pub row: NewNodeEventRow,
    pub timestamp_ms: i64,
}

pub async fn resolve_unknown_append(
    store: &Arc<LocalEventStore>,
    rows: Vec<PendingFactRow>,
    expected_head: Option<i64>,
) -> Result<Result<Vec<i64>, crate::domain::local_event::CommitBatchError>, LocalEventQueryError> {
    use crate::domain::local_event::CommitBatchError;
    use rusqlite::OptionalExtension;
    store
        .submit_query(move |connection| {
            let transaction = connection.unchecked_transaction().map_err(|error| {
                super::super::local_event_store::reader::storage_unavailable(&error)
            })?;
            let mut sequences = Vec::with_capacity(rows.len());
            for (index, pending) in rows.iter().enumerate() {
                let sequence = transaction
                    .query_row(
                        "SELECT seq FROM node_events
                 WHERE tree_id = ?1 AND node_execution_id = ?2
                   AND parent_id IS ?3 AND node_name = ?4 AND kind = ?5
                   AND attempt = ?6 AND event_type = ?7 AND session_id IS ?8
                   AND detail = ?9 AND timestamp = ?10
                   AND (?11 IS NULL OR seq = ?11)
                 ORDER BY seq LIMIT 1",
                        rusqlite::params![
                            pending.row.tree_id,
                            pending.row.node_execution_id,
                            pending.row.parent_id,
                            pending.row.node_name,
                            pending.row.kind,
                            pending.row.attempt,
                            pending.row.event_type,
                            pending.row.session_id,
                            pending.row.detail,
                            pending.timestamp_ms.max(0),
                            expected_head.map(|head| head + index as i64 + 1)
                        ],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()
                    .map_err(|error| {
                        super::super::local_event_store::reader::storage_unavailable(&error)
                    })?;
                let Some(sequence) = sequence else {
                    let advanced = transaction
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM node_events WHERE tree_id = ?1 AND seq > ?2)",
                        rusqlite::params![pending.row.tree_id, expected_head.unwrap_or(0)],
                        |row| row.get::<_, bool>(0),
                    )
                    .map_err(|error| {
                        super::super::local_event_store::reader::storage_unavailable(&error)
                    })?;
                    return Ok(Err(if advanced {
                        CommitBatchError::TreeHeadConflict
                    } else {
                        CommitBatchError::AppendOutcomeUnknown
                    }));
                };
                sequences.push(sequence);
            }
            Ok(Ok(sequences))
        })
        .await
}

fn pending_row(pending: &PendingNodeFact) -> Result<PendingFactRow, String> {
    let PendingNodeFact {
        meta,
        timestamp,
        fact,
    } = pending;
    let session_id = fact.connecting_session_id().map(str::to_owned);
    let detail = fact_codec::encode_detail(fact)
        .map_err(|error| format!("node fact encode failed: {error}"))?;
    Ok(PendingFactRow {
        row: NewNodeEventRow {
            tree_id: meta.tree_id.clone(),
            node_execution_id: meta.node_execution_id.to_string(),
            parent_id: meta.parent_id.as_ref().map(ToString::to_string),
            node_name: meta.node_name.clone(),
            kind: kind_column(meta.kind).to_string(),
            attempt: i64::from(meta.attempt),
            event_type: fact_codec::event_type(fact).to_string(),
            session_id,
            detail,
        },
        timestamp_ms: (timestamp * 1000.0) as i64,
    })
}

/// 保存された NodeExecution の ID `value` を読む。空か空白だけなら、読めない記録として失敗する。
fn stored_node_execution_id(
    value: &str,
) -> Result<crate::domain::workflow::NodeExecutionId, String> {
    crate::domain::workflow::NodeExecutionId::new(value.to_string())
        .map_err(|_| format!("stored node_execution_id '{value}' is invalid"))
}

pub fn node_meta_from_row(row: &NodeEventRow) -> Result<NodeFactMeta, String> {
    Ok(NodeFactMeta {
        tree_id: row.tree_id.clone(),
        node_execution_id: stored_node_execution_id(&row.node_execution_id)?,
        parent_id: row
            .parent_id
            .as_deref()
            .map(stored_node_execution_id)
            .transpose()?,
        node_name: row.node_name.clone(),
        kind: kind_from_column(&row.kind)?,
        attempt: u32::try_from(row.attempt)
            .map_err(|_| format!("stored attempt {} is invalid", row.attempt))?,
    })
}

/// 事実の列を node_events に追記する。
pub async fn append_facts(
    store: &Arc<LocalEventStore>,
    facts: &[PendingNodeFact],
) -> Result<(), crate::domain::workflow::WorkflowError> {
    if facts.is_empty() {
        return Ok(());
    }
    append_pending_rows(
        store,
        pending_rows(facts).map_err(crate::domain::workflow::WorkflowError::from)?,
    )
    .await
}

/// 事実の列を、追記する行の列に写す。
pub(crate) fn pending_rows(
    facts: &[PendingNodeFact],
) -> Result<Vec<PendingFactRow>, FactReadError> {
    facts
        .iter()
        .map(|fact| pending_row(fact).map_err(FactReadError::Corrupt))
        .collect()
}

/// 完了事実を含む行列は原子的に、それ以外は単一行ずつ append する。
pub async fn append_pending_rows(
    store: &Arc<LocalEventStore>,
    rows: Vec<PendingFactRow>,
) -> Result<(), crate::domain::workflow::WorkflowError> {
    if rows.is_empty() {
        return Ok(());
    }
    if rows
        .iter()
        .any(|pending| pending.row.event_type == "execution_completed")
    {
        return store
            .append_node_events(
                rows.into_iter()
                    .map(|pending| (pending.row, Some(pending.timestamp_ms)))
                    .collect(),
            )
            .await
            .map(|_| ())
            .map_err(crate::domain::workflow::WorkflowError::from);
    }
    for pending in rows {
        store
            .append_node_event(pending.row, Some(pending.timestamp_ms))
            .await
            .map_err(crate::domain::workflow::WorkflowError::from)?;
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub fn append_fact_batch_for_seed(
    store: &Arc<LocalEventStore>,
    facts: &[(NodeFactMeta, NodeFact)],
    first_timestamp_ms: i64,
    seed_identity: &str,
) -> Result<(), String> {
    use crate::adaptor::gateway::local_event_store::writer::PreparedNodeEvent;
    use crate::domain::local_event::{
        CommitIdentity, CommitOperationKind, IdempotencyBinding, LocalAtomicBatch,
    };
    use sha2::{Digest, Sha256};

    if facts.is_empty() {
        return Ok(());
    }
    let mut canonical = Vec::new();
    let mut node_events = Vec::with_capacity(facts.len());
    for (index, (meta, fact)) in facts.iter().enumerate() {
        let timestamp_ms = first_timestamp_ms.saturating_add(i64::try_from(index).unwrap_or(0));
        let pending = pending_single_fact(meta, fact, timestamp_ms)?;
        for value in [
            pending.row.tree_id.as_bytes(),
            pending.row.node_execution_id.as_bytes(),
            pending
                .row
                .parent_id
                .as_deref()
                .unwrap_or_default()
                .as_bytes(),
            pending.row.node_name.as_bytes(),
            pending.row.kind.as_bytes(),
            pending.row.event_type.as_bytes(),
            pending.row.detail.as_bytes(),
        ] {
            canonical.extend_from_slice(&(value.len() as u64).to_be_bytes());
            canonical.extend_from_slice(value);
        }
        canonical.extend_from_slice(&pending.row.attempt.to_be_bytes());
        canonical.extend_from_slice(&timestamp_ms.to_be_bytes());
        node_events.push(PreparedNodeEvent {
            row: pending.row,
            timestamp_ms,
            expect_tree_absent: index == 0,
        });
    }
    let payload_hash: [u8; 32] = Sha256::digest(&canonical).into();
    let commit_digest = Sha256::digest(
        [
            b"node-fact-seed/v1\0".as_slice(),
            seed_identity.as_bytes(),
            b"\0",
            canonical.as_slice(),
        ]
        .concat(),
    );
    let commit_id = CommitIdentity::parse(&hex::encode(commit_digest))
        .map_err(|error| format!("node fact seed commit identity is invalid: {error}"))?;
    let batch = LocalAtomicBatch {
        commit_id,
        idempotency: IdempotencyBinding {
            installation_id: store.installation_id().to_string(),
            operation_kind: CommitOperationKind::UserMutation,
            idempotency_key: format!("node-fact-seed.{}", hex::encode(payload_hash)),
            payload_hash,
        },
        expected_heads: Vec::new(),
        events: Vec::new(),
        state_mutations: Vec::new(),
    };
    let store = Arc::clone(store);
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| format!("failed to create fact seed runtime: {error}"))?;
                runtime
                    .block_on(store.commit_batch_with_node_events(batch, node_events))
                    .map(|_| ())
                    .map_err(|error| format!("node fact seed batch failed: {error}"))
            })
            .join()
            .map_err(|_| "node fact seed worker panicked".to_string())?
    })
}

/// 事実ログの読み出し元。writer プロセスの store と read-only の store の
/// どちらからでも同じ形で読める。
#[derive(Clone)]
pub enum FactLogReadBackend {
    Live(Arc<LocalEventStore>),
    ReadOnly(Arc<LocalEventReadStore>),
}

impl FactLogReadBackend {
    pub async fn run_indexed<T, F>(&self, run: F) -> Result<T, LocalEventQueryError>
    where
        T: Send + 'static,
        F: FnOnce(&rusqlite::Connection) -> Result<T, LocalEventQueryError> + Send + 'static,
    {
        match self {
            Self::Live(store) => store.submit_query(run).await,
            Self::ReadOnly(store) => store.submit_query(run).await,
        }
    }

    /// node_execution_id からその node が属する tree_id を引く。
    pub(crate) async fn tree_id_for_node(
        &self,
        node_execution_id: &str,
    ) -> Result<Option<String>, FactReadError> {
        let requested = node_execution_id.to_string();
        self.run_indexed(move |connection| {
            node_events::latest_row_for_node(connection, &requested).map_err(|error| {
                crate::adaptor::gateway::local_event_store::reader::storage_unavailable(&error)
            })
        })
        .await
        .map(|row| row.map(|row| row.tree_id))
        .map_err(FactReadError::Query)
    }
}

/// 1 tree 分の事実行列を読み出して domain の record へ復元する。
pub async fn read_tree_records_from(
    backend: &FactLogReadBackend,
    tree_id: &str,
) -> Result<Vec<NodeFactRecord>, FactReadError> {
    let rows = read_tree_rows_from(backend, tree_id).await?;
    records_from_tree_rows(&rows).map_err(FactReadError::Corrupt)
}

pub(super) async fn read_tree_rows_from(
    backend: &FactLogReadBackend,
    tree_id: &str,
) -> Result<Vec<NodeEventRow>, FactReadError> {
    let tree_id_owned = tree_id.to_string();
    backend
        .run_indexed(move |connection| {
            node_events::read_tree(connection, &tree_id_owned).map_err(|error| {
                crate::adaptor::gateway::local_event_store::reader::storage_unavailable(&error)
            })
        })
        .await
        .map_err(FactReadError::Query)
}

pub(crate) fn owned_root(
    tree_id: &str,
    detail: &str,
) -> Option<super::stored_definition::TreeRootHeader> {
    let root = super::stored_definition::read_tree_header(detail)
        .ok()
        .flatten()
        .filter(|root| {
            !root.workspace_identity.trim().is_empty()
                && crate::domain::workflow::TreeRootFact::valid_worktree_path(&root.worktree_path)
        });
    if root.is_none() {
        log::warn!("execution tree {tree_id} is unreadable: ownership unreadable");
    }
    root
}

pub(crate) fn unreadable_tree(
    rows: &[NodeEventRow],
) -> Option<crate::domain::workflow::services::fact_replay::FoldedTree> {
    use crate::domain::workflow::{
        entities::workflow_execution::ExecutionTree, services::fact_replay::FoldedTree,
        TreeRootFact, UnreadableReason,
    };
    let first = rows.first()?;
    let header = owned_root(&first.tree_id, &first.detail)?;
    let root = TreeRootFact {
        workspace_identity: header.workspace_identity,
        worktree_path: header.worktree_path,
        repository_root: header.repository_root,
        launched_as: header.launched_as,
        request: String::new(),
        definition: None,
        workflow_name: String::new(),
    };
    let terminal = terminal_fact_in_rows(rows).unwrap_or(false);
    let reason = rows.iter().find_map(|row| {
        if row.event_type == "started"
            && terminal
            && super::stored_definition::decode_terminal_started(&row.detail).is_ok()
            && node_meta_from_row(row).is_ok()
        {
            return None;
        }
        let fact_type = row.event_type.clone();
        if !terminal
            && row.seq == first.seq
            && super::stored_definition::definition_error(&row.detail)
                .ok()
                .flatten()
                .is_some()
        {
            return Some(UnreadableReason::DefinitionUnreadable { fact_type });
        }
        record_from_row(row)
            .err()
            .map(|_| match fact_codec::decode(&row.event_type, &row.detail) {
                Err(fact_codec::NodeFactDecodeError::UnknownEventType(_)) => {
                    UnreadableReason::UnknownFactType { fact_type }
                }
                _ => UnreadableReason::FactShapeMismatch { fact_type },
            })
    })?;
    let mut aggregate = ExecutionTree::restore_unreadable(
        &first.tree_id,
        &root,
        first.timestamp_ms as f64 / 1000.0,
        reason,
    );
    for row in rows.iter().filter(|row| row.parent_id.is_none()) {
        match row.event_type.as_str() {
            "archive_requested" | "restore_requested" => {
                match record_from_row(row)
                    .ok()
                    .flatten()
                    .map(|record| record.fact)
                {
                    Some(NodeFact::ArchiveRequested(fact)) => aggregate.replay_archive(Some(fact)),
                    Some(NodeFact::RestoreRequested) => aggregate.replay_archive(None),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Some(FoldedTree {
        aggregate,
        root,
        runtime_failure_reasons: Default::default(),
    })
}

pub(crate) fn terminal_fact_in_rows(rows: &[NodeEventRow]) -> Result<bool, String> {
    for row in rows {
        if fact_codec::terminal_event_types().contains(&row.event_type.as_str()) {
            return fact_codec::decode(&row.event_type, &row.detail)
                .map(|fact| fact.terminal_state().is_some())
                .map_err(|error| error.to_string());
        }
    }
    Ok(false)
}

/// 既に読んだ木へ追記された行だけを record へ復元する。
///
/// 終端の前後で started の復元が変わるため、追記に終端の事実が含まれる場合と、
/// 終端済みの木へ started が追記された場合は None を返す。呼び出し側は木を最初から読み直す。
pub(crate) fn records_from_appended_rows(
    rows: &[NodeEventRow],
    tree_is_terminal: bool,
) -> Result<Option<Vec<NodeFactRecord>>, String> {
    if terminal_fact_in_rows(rows)?
        || (tree_is_terminal && rows.iter().any(|row| row.event_type == "started"))
    {
        return Ok(None);
    }
    rows.iter()
        .filter_map(|row| record_from_row(row).transpose())
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

pub(crate) fn records_from_tree_rows(rows: &[NodeEventRow]) -> Result<Vec<NodeFactRecord>, String> {
    let terminal = terminal_fact_in_rows(rows)?;
    rows.iter()
        .filter_map(|row| {
            if terminal && row.event_type == "started" {
                Some(
                    super::stored_definition::decode_terminal_started(&row.detail).and_then(
                        |mut fact| {
                            if let NodeFact::Started(started) = &mut fact {
                                if let (Some(root), Ok(NodeFact::Started(decoded))) = (
                                    started.root.as_mut(),
                                    super::stored_definition::decode_started(&row.detail),
                                ) {
                                    root.definition = decoded.root.and_then(|root| root.definition);
                                }
                            }
                            Ok(NodeFactRecord {
                                meta: node_meta_from_row(row)?,
                                seq: row.seq,
                                timestamp_ms: row.timestamp_ms,
                                fact,
                            })
                        },
                    ),
                )
            } else {
                record_from_row(row).transpose()
            }
        })
        .collect()
}

pub(crate) async fn read_latest_record_for_node_with_event_types(
    backend: &FactLogReadBackend,
    node_execution_id: &str,
    event_types: &[&str],
) -> Result<Option<NodeFactRecord>, FactReadError> {
    let node_execution_id = node_execution_id.to_string();
    let event_types = event_types
        .iter()
        .map(|event_type| (*event_type).to_string())
        .collect::<Vec<_>>();
    backend
        .run_indexed(move |connection| {
            let event_types = event_types.iter().map(String::as_str).collect::<Vec<_>>();
            node_events::latest_row_for_node_with_event_types(
                connection,
                &node_execution_id,
                &event_types,
            )
            .map_err(|error| super::super::local_event_store::reader::storage_unavailable(&error))
        })
        .await
        .map_err(FactReadError::Query)?
        .as_ref()
        .map(record_from_row)
        .transpose()
        .map(Option::flatten)
        .map_err(FactReadError::Corrupt)
}

/// 1 tree 分の事実行列を読み出して domain の record へ復元する（writer store）。
#[cfg(any(test, feature = "test-support"))]
pub async fn read_tree_records(
    store: &Arc<LocalEventStore>,
    tree_id: &str,
) -> Result<Vec<NodeFactRecord>, FactReadError> {
    read_tree_records_from(&FactLogReadBackend::Live(Arc::clone(store)), tree_id).await
}

pub(crate) fn decode_stored_fact(
    event_type: &str,
    detail: &str,
    timestamp_ms: i64,
) -> Result<Option<NodeFact>, String> {
    match event_type {
        "archive_requested" => {
            let mut detail: serde_json::Map<String, serde_json::Value> =
                serde_json::from_str(detail).map_err(|error| error.to_string())?;
            if detail
                .get("archivedAt")
                .is_none_or(serde_json::Value::is_null)
            {
                detail.insert(
                    "archivedAt".into(),
                    serde_json::json!(timestamp_ms as f64 / 1000.0),
                );
            }
            fact_codec::decode(event_type, &serde_json::Value::Object(detail).to_string())
                .map(Some)
                .map_err(|error| error.to_string())
        }
        "started" => super::stored_definition::decode_started(detail).map(Some),
        _ => fact_codec::decode(event_type, detail)
            .map(Some)
            .map_err(|error| error.to_string()),
    }
    .map_err(|error| format!("node fact decode failed: {error}"))
}

pub fn record_from_row(row: &NodeEventRow) -> Result<Option<NodeFactRecord>, String> {
    let kind = kind_from_column(&row.kind)?;
    let attempt = u32::try_from(row.attempt)
        .map_err(|_| format!("stored attempt {} is invalid", row.attempt))?;
    let Some(fact) = decode_stored_fact(&row.event_type, &row.detail, row.timestamp_ms)? else {
        return Ok(None);
    };
    Ok(Some(NodeFactRecord {
        meta: NodeFactMeta {
            tree_id: row.tree_id.clone(),
            node_execution_id: stored_node_execution_id(&row.node_execution_id)?,
            parent_id: row
                .parent_id
                .as_deref()
                .map(stored_node_execution_id)
                .transpose()?,
            node_name: row.node_name.clone(),
            kind,
            attempt,
        },
        seq: row.seq,
        timestamp_ms: row.timestamp_ms,
        fact,
    }))
}

/// 単独の事実（human の行動等）を1行 append する。
pub async fn append_single_fact(
    store: &Arc<LocalEventStore>,
    meta: &NodeFactMeta,
    fact: &NodeFact,
    timestamp_ms: i64,
) -> Result<(), crate::domain::workflow::WorkflowError> {
    append_pending_rows(
        store,
        vec![pending_single_fact(meta, fact, timestamp_ms)
            .map_err(crate::domain::workflow::WorkflowError::technical)?],
    )
    .await
}

pub fn pending_single_fact(
    meta: &NodeFactMeta,
    fact: &NodeFact,
    timestamp_ms: i64,
) -> Result<PendingFactRow, String> {
    let detail = fact_codec::encode_detail(fact)
        .map_err(|error| format!("node fact encode failed: {error}"))?;
    let row = NewNodeEventRow {
        tree_id: meta.tree_id.clone(),
        node_execution_id: meta.node_execution_id.to_string(),
        parent_id: meta.parent_id.as_ref().map(ToString::to_string),
        node_name: meta.node_name.clone(),
        kind: kind_column(meta.kind).to_string(),
        attempt: i64::from(meta.attempt),
        event_type: fact_codec::event_type(fact).to_string(),
        session_id: fact.connecting_session_id().map(str::to_owned),
        detail,
    };
    Ok(PendingFactRow { row, timestamp_ms })
}

/// worktree に root を植えた木の識別子と root 事実（root started の追記順）。
/// `worktree_path` が None なら全木。
///
/// 絞り込みは detail JSON を Rust で読む（SQL に判定規則を持ち込まない）。
pub(crate) async fn list_tree_roots(
    backend: &FactLogReadBackend,
    worktree_path: Option<&str>,
) -> Result<Vec<(String, super::stored_definition::TreeRootHeader)>, FactReadError> {
    let rows = backend
        .run_indexed(move |connection| {
            node_events::first_tree_rows(connection, None).map_err(|error| {
                crate::adaptor::gateway::local_event_store::reader::storage_unavailable(&error)
            })
        })
        .await
        .map_err(FactReadError::Query)?;
    let mut roots = Vec::new();
    for row in rows {
        let Some(root) = owned_root(&row.tree_id, &row.detail) else {
            continue;
        };
        if worktree_path.is_none_or(|wanted| wanted == root.worktree_path) {
            roots.push((row.tree_id, root));
        }
    }
    Ok(roots)
}

pub async fn list_tree_ids(
    backend: &FactLogReadBackend,
    worktree_path: Option<&str>,
) -> Result<Vec<String>, FactReadError> {
    list_tree_roots(backend, worktree_path)
        .await
        .map(|roots| roots.into_iter().map(|(tree_id, _)| tree_id).collect())
}

/// 1 tree の fold（読み出し + 導出）。
#[cfg(any(test, feature = "test-support"))]
pub async fn fold_tree_from(
    backend: &FactLogReadBackend,
    tree_id: &str,
) -> Result<Option<crate::domain::workflow::services::fact_replay::FoldedTree>, FactReadError> {
    let rows = read_tree_rows_from(backend, tree_id).await?;
    fold_tree_rows(tree_id, &rows)
}

pub(super) fn fold_tree_rows(
    tree_id: &str,
    rows: &[NodeEventRow],
) -> Result<Option<crate::domain::workflow::services::fact_replay::FoldedTree>, FactReadError> {
    match records_from_tree_rows(rows) {
        Ok(records) => {
            crate::domain::workflow::services::fact_replay::fold_execution_tree(tree_id, &records)
                .map_err(FactReadError::Corrupt)
        }
        Err(error) => unreadable_tree(rows)
            .map(Some)
            .ok_or(FactReadError::Corrupt(error)),
    }
}

/// fold 済み read model から実行 metadata record を導出する。
pub(crate) fn metadata_record_from_read_model(
    model: &crate::domain::workflow::ExecutionTree,
) -> crate::domain::local_event::WorkflowExecutionMetadataRecord {
    crate::domain::local_event::WorkflowExecutionMetadataRecord {
        execution_id: model.id.clone(),
        workflow_name: model.workflow_name.clone(),
        status: model.status,
        worktree_path: model.worktree_path.clone(),
        current_node: model.current_node.clone(),
        started_at_bits: model.started_at.to_bits(),
        updated_at_bits: model.updated_at.to_bits(),
        completed_at_bits: model.completed_at.map(f64::to_bits),
        total_token_usage: model.total_token_usage.clone(),
    }
}

/// 接続の索引が変わらない間だけ、domain が導いた接続先を再利用する。
#[derive(Default)]
pub(in crate::adaptor::gateway) struct SessionAttachmentCache {
    entries: tokio::sync::Mutex<std::collections::BTreeMap<String, (i64, NodeFactRecord)>>,
}

/// 索引の末尾にある接続の事実を読む。現在の接続先は domain が再生結果から決める。
pub(in crate::adaptor::gateway) async fn find_session_attachment_record(
    backend: &FactLogReadBackend,
    session_id: &str,
) -> Result<Option<NodeFactRecord>, FactReadError> {
    let query_session = session_id.to_owned();
    let row = backend
        .run_indexed(move |connection| {
            node_events::latest_session_attachment(connection, &query_session).map_err(|error| {
                super::super::local_event_store::reader::storage_unavailable(&error)
            })
        })
        .await
        .map_err(FactReadError::Query)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let record = record_from_row(&row)?
        .ok_or_else(|| "session attachment index points to a retired fact".to_string())?;
    let attached = record.fact.connecting_session_id().ok_or_else(|| {
        FactReadError::Corrupt("session attachment index points to a non-attachment fact".into())
    })?;
    if attached != session_id {
        return Err(FactReadError::Corrupt(
            "session attachment index identity mismatch".to_string(),
        ));
    }
    Ok(Some(record))
}

impl SessionAttachmentCache {
    pub(in crate::adaptor::gateway) async fn locate(
        &self,
        backend: &FactLogReadBackend,
        session_id: &str,
    ) -> Result<Option<NodeFactRecord>, FactReadError> {
        let Some(latest) = find_session_attachment_record(backend, session_id).await? else {
            return Ok(None);
        };
        if let Some((seq, cached)) = self.entries.lock().await.get(session_id) {
            if *seq == latest.seq && cached.meta.tree_id == latest.meta.tree_id {
                return Ok(Some(cached.clone()));
            }
        }
        let current = replay_session_attachment(
            backend,
            session_id.to_owned(),
            latest.meta.tree_id,
            latest.seq,
        )
        .await?;
        if let Some(current) = &current {
            let mut entries = self.entries.lock().await;
            const MAX_CACHED_SESSIONS: usize = 256;
            if entries.len() >= MAX_CACHED_SESSIONS && !entries.contains_key(session_id) {
                entries.pop_first();
            }
            entries.insert(session_id.to_owned(), (latest.seq, current.clone()));
        }
        Ok(current)
    }
}

async fn replay_session_attachment(
    backend: &FactLogReadBackend,
    session: String,
    tree: String,
    through: i64,
) -> Result<Option<NodeFactRecord>, FactReadError> {
    let query_session = session.clone();
    let query_tree = tree.clone();
    let rows = backend
        .run_indexed(move |connection| {
            node_events::session_connection_history(
                connection,
                &query_tree,
                &query_session,
                through,
            )
            .map_err(|error| super::super::local_event_store::reader::storage_unavailable(&error))
        })
        .await?;
    let records = decode_session_rows(rows)?;
    let facts = fold_session_records(&tree, &records)?;
    Ok(current_session_attachment(&facts, &records, &session).cloned())
}

pub(in crate::adaptor::gateway) fn current_session_attachment<'a>(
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

pub(in crate::adaptor::gateway) fn fold_session_records(
    tree_id: &str,
    records: &[NodeFactRecord],
) -> Result<crate::domain::agent_session::services::TreeSessionFacts, String> {
    let mut facts = crate::domain::agent_session::services::TreeSessionFacts::new(tree_id);
    for record in records {
        facts
            .push(record)
            .map_err(|error| format!("invalid Session facts: {error:?}"))?;
    }
    Ok(facts)
}

pub(in crate::adaptor::gateway) fn decode_session_rows(
    rows: Vec<crate::adaptor::gateway::local_event_store::node_events::NodeEventRow>,
) -> Result<Vec<NodeFactRecord>, FactReadError> {
    let mut records = Vec::with_capacity(rows.len());
    for row in rows {
        if row.event_type == "started" {
            records.push(NodeFactRecord {
                meta: node_meta_from_row(&row)?,
                seq: row.seq,
                timestamp_ms: row.timestamp_ms,
                fact:
                    crate::adaptor::gateway::workflow::stored_definition::decode_terminal_started(
                        &row.detail,
                    )?,
            });
        } else if let Some(record) = record_from_row(&row)? {
            records.push(record);
        }
    }
    Ok(records)
}

#[cfg(test)]
#[path = "fact_log_test.rs"]
mod fact_log_tests;
