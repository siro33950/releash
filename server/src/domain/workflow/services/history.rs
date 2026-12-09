//! Workflow history entry construction rules.

use crate::domain::workflow::NodeDefinitionId;
use crate::domain::workflow::NodeExecutionId;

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

/// 前に止めた実行と、これから始める実行が、同じ親スコープで同じ定義を実行するかを決める。
pub(crate) fn same_retry_target(
    previous_definition: &NodeDefinitionId,
    previous_parent: Option<&NodeExecutionId>,
    definition: &NodeDefinitionId,
    parent: Option<&NodeExecutionId>,
) -> bool {
    previous_definition == definition && previous_parent == parent
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PendingRestart {
    pub node_execution_id: NodeExecutionId,
    /// 再実行する Node の定義。
    pub definition_id: NodeDefinitionId,
    pub parent_scope_id: Option<NodeExecutionId>,
}

/// 待っている再実行が、これから始める定義と親スコープに当たれば取り出し、置き換える実行の id を返す。
pub(crate) fn consume_restart(
    pending: &mut Option<PendingRestart>,
    definition: &NodeDefinitionId,
    parent: Option<&NodeExecutionId>,
) -> Option<NodeExecutionId> {
    pending
        .take()
        .filter(|previous| {
            same_retry_target(
                &previous.definition_id,
                previous.parent_scope_id.as_ref(),
                definition,
                parent,
            )
        })
        .map(|previous| previous.node_execution_id)
}
