//! Workflow history entry construction rules.

#[cfg(test)]
#[path = "history_test.rs"]
mod history_tests;

/// 最新の実行ごとに、置き換えられた過去の実行を古い順に並べる。
///
/// `nodes` は、実行の ID と、その実行が置き換えた古い実行の ID の組である。
/// 置き換えられた実行は、状態に関係なく過去の実行として並べる。
pub(crate) fn retry_history_chains<'a>(
    nodes: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Vec<(String, Vec<String>)> {
    use std::collections::{HashMap, HashSet};
    let nodes: HashMap<_, _> = nodes.into_iter().collect();
    let predecessors: HashSet<_> = nodes
        .values()
        .filter_map(|predecessor| *predecessor)
        .collect();
    let mut chains = Vec::new();
    for (&head, &predecessor) in &nodes {
        if predecessor.is_none() || predecessors.contains(head) {
            continue;
        }
        let mut chain = Vec::new();
        let mut cursor = predecessor;
        let mut visited = HashSet::new();
        while let Some(id) = cursor {
            if !visited.insert(id) {
                break;
            }
            let Some(&previous) = nodes.get(id) else {
                break;
            };
            chain.push(id.to_string());
            cursor = previous;
        }
        chain.reverse();
        chains.push((head.to_string(), chain));
    }
    chains
}

pub(crate) fn same_retry_target(
    previous_name: &str,
    previous_parent: Option<&str>,
    name: &str,
    parent: Option<&str>,
) -> bool {
    previous_name == name && previous_parent == parent
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PendingRestart {
    pub node_execution_id: String,
    pub node_name: String,
    pub parent_scope_id: Option<String>,
}

pub(crate) fn consume_restart(
    pending: &mut Option<PendingRestart>,
    name: &str,
    parent: Option<&str>,
) -> Option<String> {
    pending
        .take()
        .filter(|previous| {
            same_retry_target(
                &previous.node_name,
                previous.parent_scope_id.as_deref(),
                name,
                parent,
            )
        })
        .map(|previous| previous.node_execution_id)
}
