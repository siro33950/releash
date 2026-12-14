use crate::adaptor::gateway::workflow::fact_codec;
use serde::Deserialize;
use serde_json::Value;

use crate::domain::workflow::{
    ExecutionParentRef, ExecutionTreeLaunch, NodeFact, StartedFact, TreeRootFact,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TreeRootHeader {
    #[serde(default)]
    pub(crate) repository_root: Option<String>,
    pub(crate) workspace_identity: String,
    pub(crate) worktree_path: String,
    pub(crate) launched_as: ExecutionTreeLaunch,
}

#[derive(Deserialize)]
struct HeaderRecord {
    root: Option<TreeRootHeader>,
}

pub(crate) fn read_tree_header(detail: &str) -> Result<Option<TreeRootHeader>, String> {
    serde_json::from_str::<HeaderRecord>(detail)
        .map(|record| record.root)
        .map_err(|error| format!("tree root metadata is unavailable: {error}"))
}

#[derive(Deserialize)]
pub struct TreeRootContext {
    #[serde(skip)]
    pub(crate) inheritance: Option<crate::domain::workflow::value_objects::ConversationInheritance>,
    #[serde(flatten)]
    pub(crate) header: TreeRootHeader,
    pub definition: Value,
}

impl TreeRootContext {
    pub(crate) fn node(&self, id: &str) -> Option<&Value> {
        self.definition
            .get("nodes")?
            .as_array()?
            .iter()
            .find(|node| node["id"].as_str() == Some(id))
    }
}

pub(crate) fn session_definition_ids(
    connection: &rusqlite::Connection,
    tree: &str,
    node: &str,
) -> rusqlite::Result<Option<(String, String)>> {
    use rusqlite::OptionalExtension;
    connection.query_row(
        "WITH RECURSIVE started(id) AS (
            SELECT json_extract(detail, '$.definitionId') FROM node_events
            WHERE tree_id = ?1 AND node_execution_id = ?2 AND event_type = 'started'
        ), sources(id) AS (
            SELECT id FROM started UNION
            SELECT json_extract(item.value, '$.source')
            FROM sources JOIN node_events ON tree_id = ?1 AND event_type = 'item_definitions_created'
            JOIN json_each(node_events.detail) item ON json_extract(item.value, '$.id') = sources.id
        ) SELECT started.id, sources.id FROM started, sources WHERE NOT EXISTS (
            SELECT 1 FROM node_events, json_each(detail) item
            WHERE tree_id = ?1 AND event_type = 'item_definitions_created'
              AND json_extract(item.value, '$.id') = sources.id
        ) LIMIT 1",
        [tree, node],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional()
}

pub fn read_tree_context(detail: &str) -> Result<Option<TreeRootContext>, String> {
    #[derive(Deserialize)]
    struct Record {
        root: Option<TreeRootContext>,
        inheritance: Option<crate::domain::workflow::value_objects::ConversationInheritance>,
        worktree: Option<crate::domain::workflow::IsolatedWorktree>,
    }
    serde_json::from_str::<Record>(detail)
        .map(|record| {
            record.root.map(|mut root| {
                root.inheritance = record.inheritance.or_else(|| {
                    record.worktree.map(|tree| {
                        crate::domain::workflow::value_objects::ConversationInheritance::Never {
                            worktree: Some(tree),
                        }
                    })
                });
                root
            })
        })
        .map_err(|error| format!("tree root metadata is unavailable: {error}"))
}

#[derive(Deserialize)]
struct StartedRecord {
    #[serde(rename = "definitionId")]
    definition_id: String,
    inheritance: Option<crate::domain::workflow::value_objects::ConversationInheritance>,
    worktree: Option<crate::domain::workflow::IsolatedWorktree>,
    parent: Option<ExecutionParentRef>,
    root: Option<RootRecord>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RootRecord {
    #[serde(default)]
    repository_root: Option<String>,
    workspace_identity: String,
    worktree_path: String,
    request: String,
    #[serde(default)]
    workflow_name: String,
    definition: Box<serde_json::value::RawValue>,
    launched_as: ExecutionTreeLaunch,
}

pub fn decode_started(detail: &str) -> Result<NodeFact, String> {
    fact_codec::decode("started", detail).map_err(|error| error.to_string())
}

pub(crate) fn definition_error(detail: &str) -> Result<Option<String>, String> {
    let record: StartedRecord = serde_json::from_str(detail).map_err(|error| error.to_string())?;
    record
        .root
        .map(|root| {
            let mut deserializer = serde_json::Deserializer::from_str(root.definition.get());
            Ok(
                fact_codec::workflow_definition_snapshot_serde::deserialize(&mut deserializer)
                    .err()
                    .map(|error| format!("Workflow definition is unavailable: {error}")),
            )
        })
        .transpose()
        .map(Option::flatten)
}

pub(crate) fn decode_terminal_started(detail: &str) -> Result<NodeFact, String> {
    let record: StartedRecord = serde_json::from_str(detail).map_err(|error| error.to_string())?;
    let root = record
        .root
        .map(|root| {
            Ok::<_, String>(Box::new(TreeRootFact {
                repository_root: root.repository_root,
                workspace_identity: root.workspace_identity,
                worktree_path: root.worktree_path,
                request: root.request,
                workflow_name: root.workflow_name,
                definition: None,
                launched_as: root.launched_as,
            }))
        })
        .transpose()?;
    Ok(NodeFact::Started(StartedFact {
        definition_id: crate::domain::workflow::NodeDefinitionId::new(record.definition_id)
            .map_err(|error| error.to_string())?,
        inheritance: record.inheritance.unwrap_or(
            crate::domain::workflow::value_objects::ConversationInheritance::Never {
                worktree: record.worktree,
            },
        ),
        parent: record.parent,
        root,
    }))
}

#[cfg(test)]
#[path = "stored_definition_test.rs"]
mod stored_definition_tests;
