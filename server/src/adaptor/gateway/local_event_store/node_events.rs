//! Row-level access to the unified-node fact log (`node_events`).
//!
//! State is derived by the domain fold on the read side, so this module knows
//! nothing about the fact vocabulary beyond the column shapes.

use rusqlite::Connection;

/// A fact about to be appended. `seq` and `timestamp` are assigned by the
/// store at append time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNodeEventRow {
    pub tree_id: String,
    pub node_execution_id: String,
    pub parent_id: Option<String>,
    pub node_name: String,
    pub kind: String,
    pub attempt: i64,
    pub event_type: String,
    pub session_id: Option<String>,
    pub detail: String,
}

/// A stored fact row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeEventRow {
    pub tree_id: String,
    pub seq: i64,
    pub node_execution_id: String,
    pub parent_id: Option<String>,
    pub node_name: String,
    pub kind: String,
    pub attempt: i64,
    pub event_type: String,
    pub session_id: Option<String>,
    pub detail: String,
    pub timestamp_ms: i64,
}

/// Append one fact row. `seq` is `MAX(seq) + 1` within the tree, computed
/// inside the single INSERT statement so the append is atomic on its own.
pub fn append_node_event(
    connection: &Connection,
    row: &NewNodeEventRow,
    timestamp_ms: i64,
) -> Result<i64, rusqlite::Error> {
    connection.query_row(
        "INSERT INTO node_events (
             tree_id, seq, node_execution_id, parent_id, node_name,
             kind, attempt, event_type, session_id, detail, timestamp
         )
         SELECT ?1, COALESCE(MAX(seq), 0) + 1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10
         FROM node_events WHERE tree_id = ?1
         RETURNING seq",
        rusqlite::params![
            row.tree_id,
            row.node_execution_id,
            row.parent_id,
            row.node_name,
            row.kind,
            row.attempt,
            row.event_type,
            row.session_id,
            row.detail,
            timestamp_ms,
        ],
        |row| row.get(0),
    )
}

/// Physically delete every row of one tree. This is the delete operation's
/// meaning (removing the data), not a fact append.
pub fn delete_tree(connection: &Connection, tree_id: &str) -> Result<usize, rusqlite::Error> {
    connection.execute("DELETE FROM node_events WHERE tree_id = ?1", [tree_id])
}

fn row_from_sql(row: &rusqlite::Row<'_>) -> Result<NodeEventRow, rusqlite::Error> {
    Ok(NodeEventRow {
        tree_id: row.get(0)?,
        seq: row.get(1)?,
        node_execution_id: row.get(2)?,
        parent_id: row.get(3)?,
        node_name: row.get(4)?,
        kind: row.get(5)?,
        attempt: row.get(6)?,
        event_type: row.get(7)?,
        session_id: row.get(8)?,
        detail: row.get(9)?,
        timestamp_ms: row.get(10)?,
    })
}

const ROW_COLUMNS: &str = concat!(
    "tree_id, seq, node_execution_id, parent_id, node_name, ",
    "kind, attempt, event_type, session_id, detail, timestamp"
);

/// Read one tree's facts in append order.
pub fn read_tree(
    connection: &Connection,
    tree_id: &str,
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events WHERE tree_id = ?1 ORDER BY seq"
    ))?;
    let rows = statement.query_map([tree_id], row_from_sql)?;
    rows.collect()
}

/// Read the facts of one tree appended after `seq`, in append order.
pub fn read_tree_after(
    connection: &Connection,
    tree_id: &str,
    seq: i64,
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events WHERE tree_id = ?1 AND seq > ?2 ORDER BY seq"
    ))?;
    let rows = statement.query_map(rusqlite::params![tree_id, seq], row_from_sql)?;
    rows.collect()
}

pub(crate) fn reference_identity_facts_after(
    connection: &Connection,
    tree_id: &str,
    seq: i64,
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events WHERE tree_id = ?1 AND seq > ?2 AND event_type IN ('started', 'item_definitions_created') ORDER BY seq"
    ))?;
    let rows = statement.query_map(rusqlite::params![tree_id, seq], row_from_sql)?;
    rows.collect()
}

/// Every tree with its latest `seq`. Each tree is reached through the primary
/// key, so the cost follows the number of trees, not the number of facts.
pub fn tree_heads(connection: &Connection) -> Result<Vec<(String, i64)>, rusqlite::Error> {
    let mut statement = connection.prepare(
        "WITH RECURSIVE trees(tree_id) AS (
             SELECT MIN(tree_id) FROM node_events
             UNION ALL
             SELECT (SELECT MIN(tree_id) FROM node_events WHERE tree_id > trees.tree_id)
             FROM trees WHERE trees.tree_id IS NOT NULL
         )
         SELECT tree_id, (SELECT MAX(seq) FROM node_events WHERE tree_id = trees.tree_id)
         FROM trees WHERE tree_id IS NOT NULL",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

pub(crate) fn session_rows(
    connection: &Connection,
    tree_id: &str,
    node_id: &str,
    activity_only: bool,
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    let selected = if activity_only {
        "SELECT e.seq FROM ancestors a JOIN node_events e ON e.node_execution_id=a.id
            WHERE e.tree_id=?1 AND e.event_type='started'
         UNION SELECT e.seq FROM connected c JOIN node_events e ON e.node_execution_id=c.id
            WHERE e.tree_id=?1 AND e.event_type IN ('session_attached','session_inherited')
         UNION SELECT (SELECT e.seq FROM node_events e WHERE e.tree_id=?1
            AND e.node_execution_id=c.id AND e.event_type=t.column1 ORDER BY e.seq DESC LIMIT 1)
            FROM connected c CROSS JOIN (VALUES ('agent_activity_observed'),('stop_received'),('resume_requested')) t"
    } else {
        "SELECT seq FROM node_events WHERE tree_id=?1 AND
         ((event_type='started' AND node_execution_id IN ancestors)
          OR (parent_id IS NULL AND event_type IN ('archive_requested','restore_requested'))
          OR (node_execution_id IN connected AND event_type IN
              ('standalone_session_node_completed','session_attached','session_inherited','session_continuation_admitted','process_exited',
               'resume_requested','stop_received','agent_activity_observed','session_node_renamed','provider_session_title_observed')))"
    };
    let mut statement = connection.prepare(&format!(
        "WITH RECURSIVE connected(id) AS (
             SELECT ?2 UNION SELECT node_execution_id FROM node_events WHERE tree_id=?1
             AND session_id IN (SELECT session_id FROM node_events WHERE tree_id=?1 AND node_execution_id=?2
               AND event_type IN ('session_attached','session_inherited'))
             AND event_type IN ('session_attached','session_inherited')
         ), ancestors(id) AS (
             SELECT id FROM connected UNION SELECT e.parent_id FROM node_events e
             JOIN ancestors a ON a.id=e.node_execution_id WHERE e.tree_id=?1
             AND e.event_type='started' AND e.parent_id IS NOT NULL
         )
         SELECT {ROW_COLUMNS} FROM node_events WHERE tree_id=?1 AND seq IN ({selected}) ORDER BY seq"
    ))?;
    let rows = statement.query_map(rusqlite::params![tree_id, node_id], row_from_sql)?;
    rows.collect()
}

pub(crate) fn title_session_delta(
    connection: &Connection,
    tree: &str,
    after: i64,
    through: i64,
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    let mut stmt = connection.prepare(&format!("SELECT {ROW_COLUMNS} FROM node_events WHERE tree_id=?1 AND seq>?2 AND seq<=?3 AND event_type IN ('started','session_attached','session_inherited','process_exited','archive_requested','restore_requested','resume_requested','session_node_renamed','provider_session_title_observed','stop_received','agent_activity_observed','session_continuation_admitted') ORDER BY seq"))?;
    let rows = stmt.query_map(rusqlite::params![tree, after, through], row_from_sql)?;
    rows.collect()
}

pub fn provider_session_tree_heads(
    connection: &Connection,
) -> Result<Vec<(String, i64)>, rusqlite::Error> {
    let mut statement = connection.prepare(
        "SELECT candidates.tree_id, (SELECT MAX(seq) FROM node_events WHERE tree_id = candidates.tree_id)
         FROM (SELECT DISTINCT tree_id FROM node_events WHERE event_type = 'session_attached'
               AND json_extract(detail, '$.providerSessionId') IS NOT NULL) candidates"
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

pub(crate) fn reference_heads(
    connection: &Connection,
    trees: &std::collections::HashSet<String>,
) -> Result<Vec<(String, i64)>, rusqlite::Error> {
    let mut statement =
        connection.prepare("SELECT MAX(seq) FROM node_events WHERE tree_id = ?1")?;
    let mut heads = Vec::new();
    for tree in trees {
        let head: Option<i64> = statement.query_row([tree], |row| row.get(0))?;
        if let Some(head) = head {
            heads.push((tree.clone(), head));
        }
    }
    Ok(heads)
}

pub(crate) fn workspace_reference_trees(
    connection: &Connection,
    workspace: &str,
) -> Result<Vec<String>, rusqlite::Error> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT tree_id FROM node_events
         WHERE event_type = 'started' AND parent_id IS NULL
         AND CASE WHEN json_valid(detail) THEN json_extract(detail, '$.root.worktreePath') END = ?1
",
    )?;
    let rows = statement.query_map([workspace], |row| row.get(0))?;
    rows.collect()
}

pub(crate) fn standalone_roots_after(
    connection: &Connection,
    tree: &str,
    after: i64,
) -> Result<Vec<String>, rusqlite::Error> {
    let mut statement = connection.prepare(
        "SELECT node_name FROM node_events WHERE tree_id = ?1 AND seq > ?2 AND event_type = 'started'
         AND parent_id IS NULL AND kind = 'session' AND node_execution_id = tree_id ORDER BY seq"
    )?;
    let rows = statement.query_map(rusqlite::params![tree, after], |row| row.get(0))?;
    rows.collect()
}

/// First root fact (`parent_id IS NULL`) of the given event type in one tree,
/// selected by the smallest seq.
#[cfg(any(test, feature = "test-support"))]
pub fn first_root_row_of_tree(
    connection: &Connection,
    tree_id: &str,
    root_event_type: &str,
) -> Result<Option<NodeEventRow>, rusqlite::Error> {
    Ok(first_root_rows_for_trees(connection, &[tree_id.to_string()], root_event_type)?.pop())
}

/// Latest fact row of one node execution (used to resolve a node's identity
/// columns for facts that only carry the node execution id).
pub(crate) fn latest_row_for_node(
    connection: &Connection,
    node_execution_id: &str,
) -> Result<Option<NodeEventRow>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events
         WHERE node_execution_id = ?1 ORDER BY seq DESC LIMIT 1"
    ))?;
    let mut rows = statement.query_map([node_execution_id], row_from_sql)?;
    rows.next().transpose()
}

pub fn latest_row_for_node_with_event_types(
    connection: &Connection,
    node_execution_id: &str,
    event_types: &[&str],
) -> Result<Option<NodeEventRow>, rusqlite::Error> {
    if event_types.is_empty() {
        return Ok(None);
    }
    let placeholders = (2..event_types.len() + 2)
        .map(|index| format!("?{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events
         WHERE node_execution_id = ?1 AND event_type IN ({placeholders})
         ORDER BY seq DESC LIMIT 1",
    ))?;
    let parameters = std::iter::once(node_execution_id).chain(event_types.iter().copied());
    let mut rows = statement.query_map(rusqlite::params_from_iter(parameters), row_from_sql)?;
    rows.next().transpose()
}

#[cfg(any(test, feature = "test-support"))]
pub fn first_row_for_tree_with_event_types(
    connection: &Connection,
    tree_id: &str,
    event_types: &[&str],
) -> Result<Option<NodeEventRow>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events
         WHERE event_type = ?1 AND tree_id = ?2 ORDER BY seq LIMIT 1"
    ))?;
    let mut first: Option<NodeEventRow> = None;
    for event_type in event_types {
        let mut rows = statement.query_map([*event_type, tree_id], row_from_sql)?;
        if let Some(row) = rows.next().transpose()? {
            if first.as_ref().is_none_or(|first| row.seq < first.seq) {
                first = Some(row);
            }
        }
    }
    Ok(first)
}

#[cfg(any(test, feature = "test-support"))]
pub fn rows_for_event_types(
    connection: &Connection,
    event_types: &[&str],
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    if event_types.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = (1..=event_types.len())
        .map(|index| format!("?{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events
         WHERE event_type IN ({placeholders})
         ORDER BY node_execution_id, seq",
    ))?;
    let rows = statement.query_map(rusqlite::params_from_iter(event_types), row_from_sql)?;
    rows.collect()
}

/// First row of one tree (the root started fact).
pub fn first_row_of_tree(
    connection: &Connection,
    tree_id: &str,
) -> Result<Option<NodeEventRow>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events
         WHERE tree_id = ?1 ORDER BY seq ASC LIMIT 1"
    ))?;
    let mut rows = statement.query_map([tree_id], row_from_sql)?;
    rows.next().transpose()
}

pub(crate) fn first_tree_rows(
    connection: &Connection,
    ids: Option<&[String]>,
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    let (filter, ids) = match ids {
        Some(ids) => (
            "WHERE tree_id IN (SELECT value FROM json_each(?1))",
            Some(serde_json::to_string(ids).expect("serializable tree IDs")),
        ),
        None => ("", None),
    };
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events WHERE (tree_id, seq) IN
         (SELECT tree_id, MIN(seq) FROM node_events {filter} GROUP BY tree_id)
         ORDER BY timestamp, tree_id"
    ))?;
    let rows = statement.query_map(rusqlite::params_from_iter(ids), row_from_sql)?;
    rows.collect()
}

/// List every root fact of the given event type (`parent_id IS NULL`),
/// oldest tree first. The event type is a caller-provided narrowing value so
/// the fact vocabulary stays owned by the domain.
#[cfg(any(test, feature = "test-support"))]
pub fn list_tree_roots(
    connection: &Connection,
    root_event_type: &str,
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events
         WHERE parent_id IS NULL AND event_type = ?1
         ORDER BY timestamp, tree_id, seq"
    ))?;
    let rows = statement.query_map([root_event_type], row_from_sql)?;
    rows.collect()
}

const FIRST_ROOT_SEQUENCES: &str = "SELECT tree_id, MIN(seq) FROM node_events
    WHERE parent_id IS NULL AND event_type = ?1";

pub fn tree_root_identities(
    connection: &Connection,
    root_event_type: &str,
) -> Result<std::collections::HashMap<String, (i64, i64)>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT tree_id, seq, timestamp FROM node_events WHERE (tree_id, seq) IN (
            {FIRST_ROOT_SEQUENCES} GROUP BY tree_id)"
    ))?;
    let rows = statement.query_map([root_event_type], |row| {
        Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
    })?;
    rows.collect()
}

#[cfg(any(test, feature = "test-support"))]
pub fn first_root_rows_for_trees(
    connection: &Connection,
    tree_ids: &[String],
    root_event_type: &str,
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    if tree_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events WHERE (tree_id, seq) IN (
            {FIRST_ROOT_SEQUENCES}
            AND tree_id IN (SELECT value FROM json_each(?2)) GROUP BY tree_id)"
    ))?;
    let rows = statement.query_map(
        rusqlite::params![
            root_event_type,
            serde_json::to_string(tree_ids).expect("serializable tree ids")
        ],
        row_from_sql,
    )?;
    rows.collect()
}

pub(crate) fn latest_session_attachment(
    connection: &Connection,
    session_id: &str,
) -> Result<Option<NodeEventRow>, rusqlite::Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM node_events
         WHERE session_id = ?1 ORDER BY tree_id DESC, seq DESC LIMIT 1"
    ))?;
    let mut rows = statement.query_map([session_id], row_from_sql)?;
    rows.next().transpose()
}

#[cfg(any(test, feature = "test-support"))]
pub fn latest_root_rows_for_trees(
    connection: &Connection,
    tree_ids: &[String],
    event_types: &[&str],
) -> Result<Vec<NodeEventRow>, rusqlite::Error> {
    let transaction = connection.unchecked_transaction()?;
    let mut result = Vec::new();
    for chunk in tree_ids.chunks(128) {
        let ids = vec!["?"; chunk.len()].join(",");
        let types = vec!["?"; event_types.len()].join(",");
        let mut statement = transaction.prepare(&format!(
            "SELECT {ROW_COLUMNS} FROM node_events WHERE (tree_id, seq) IN (
                SELECT tree_id, MAX(seq) FROM node_events
                WHERE tree_id IN ({ids}) AND parent_id IS NULL AND event_type IN ({types})
                GROUP BY tree_id) ORDER BY tree_id"
        ))?;
        let parameters = chunk
            .iter()
            .map(String::as_str)
            .chain(event_types.iter().copied());
        result.extend(
            statement
                .query_map(rusqlite::params_from_iter(parameters), row_from_sql)?
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    transaction.commit()?;
    Ok(result)
}
