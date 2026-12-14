use std::collections::{HashMap, HashSet};

use crate::domain::workflow::entities::workflow_execution::{ExecutionTree, RuntimeNodeExecution};
use crate::domain::workflow::{
    Artifact, NodeDefinitionId, NodeFactRecord, ResolvedFanoutSpec, ResolvedNodeDefinition,
    ResolvedWorkflowDefinition, TreeRootFact, WorkflowError,
};

use super::{fact_replay, reference};
use crate::domain::workflow::{NodeFact, ResolvedItemsSource, WorkflowValue};

fn definition_id(record: &NodeFactRecord) -> Option<&NodeDefinitionId> {
    match &record.fact {
        NodeFact::Started(started) => Some(&started.definition_id),
        _ => None,
    }
}

fn recorded_workflow(
    tree_id: &str,
    records: &[NodeFactRecord],
) -> Result<ResolvedWorkflowDefinition, WorkflowError> {
    let first = records
        .first()
        .ok_or_else(|| WorkflowError::NotFound(tree_id.into()))?;
    let mut definition = match &first.fact {
        NodeFact::Started(s) => s.root.as_ref().and_then(|r| r.definition.clone()),
        _ => None,
    }
    .ok_or_else(|| {
        WorkflowError::IncompatibleStoredEvent(format!(
            "missing workflow definition for '{tree_id}'"
        ))
    })?;
    for record in records {
        if let NodeFact::ItemDefinitionsCreated(items) = &record.fact {
            definition = definition
                .with_restored_item_definitions(items)
                .map_err(|e| WorkflowError::CorruptStoredState(e.to_string()))?;
        }
    }
    Ok(definition)
}

struct NodeArtifact {
    node: RuntimeNodeExecution,
    settled_seq: i64,
}

struct ArtifactQuery<'a> {
    root: &'a TreeRootFact,
    /// root の定義に、実行木の `ItemDefinitionsCreated` を記録された順に全部加えた定義。
    workflow: ResolvedWorkflowDefinition,
    terminal: Option<&'a NodeFactRecord>,
    archive_records: Vec<&'a NodeFactRecord>,
    starts: Vec<&'a NodeFactRecord>,
    by_node: HashMap<&'a str, Vec<&'a NodeFactRecord>>,
    children: HashMap<&'a str, Vec<&'a NodeFactRecord>>,
    submitted_artifact_sequences: HashSet<i64>,
}

/// 表示名を指定して、Node が最後に出した Artifact を引く。
///
/// 表示名を定義の ID に解決し、その定義を実行した NodeExecution が出した最後の Artifact を返す。
/// 定義はあるが Artifact がまだ無いときは None を返す。
/// `records` は、実行木 `tree_id` の事実を記録された順に並べたものである。
///
/// 最後とは、提出が最も新しいものである。
/// 専用の worktree で実行された Node の Artifact には、その worktree の情報を加える。
/// 提出の事実から決めた Artifact には、提出した request の ID と提出の時刻を持たせる。
///
/// 終わった実行木で、最初の事実から workflow 定義を読めないときは、定義を使わずに
/// `latest_artifact_without_definition` の規則で返す。
///
/// 最初の事実が無いときは `WorkflowError::NotFound`、その表示名を持つ定義が 1 つも無いときは
/// `WorkflowError::validation` の失敗を返す。上の場合を除いて、最初の事実から workflow 定義を
/// 読めないときは `WorkflowError::IncompatibleStoredEvent`、事実から Artifact を導けないときは
/// `WorkflowError::CorruptStoredState` で失敗する。
pub fn latest_artifact_by_display_name(
    tree_id: &str,
    records: &[NodeFactRecord],
    display_name: &str,
) -> Result<Option<Artifact>, WorkflowError> {
    if finished_without_definition(records) {
        return latest_artifact_without_definition(tree_id, records, display_name);
    }
    let workflow = recorded_workflow(tree_id, records)?;
    let definitions = matching_definitions(tree_id, &workflow, display_name)?;
    derive_artifact(
        ArtifactQuery::new(tree_id, records, workflow)?,
        &definitions,
    )
}

/// 実行木が終わっていて、最初の事実が workflow 定義を持たないかを返す。
fn finished_without_definition(records: &[NodeFactRecord]) -> bool {
    let without_definition = records.first().is_some_and(|first| {
        matches!(&first.fact, NodeFact::Started(started)
            if started.root.as_ref().is_some_and(|root| root.definition.is_none()))
    });
    without_definition
        && records
            .iter()
            .any(|record| record.fact.terminal_state().is_some())
}

/// 終わった実行木で workflow 定義を読めないときに、表示名を指定して、Node が最後に出した Artifact を引く。
///
/// 定義を使わない。事実に記録された Node 名が `display_name` と同じ NodeExecution を対象にする。
/// NodeExecution の Artifact は、その NodeExecution とその下の NodeExecution の事実と、
/// 実行木が終わった事実から導く。実行木が終わった事実より後の事実は使わない。
/// 最後の決め方と、専用の worktree の情報、提出した request の ID、提出の時刻の持たせ方は、
/// `latest_artifact_by_display_name` と同じである。contract は、`ArtifactProduced` の事実が持つものを使う。
/// その Node 名の NodeExecution が無いときと、Artifact がまだ無いときは None を返す。
/// 事実から Artifact を導けないときは `WorkflowError::CorruptStoredState` で失敗する。
fn latest_artifact_without_definition(
    tree_id: &str,
    records: &[NodeFactRecord],
    display_name: &str,
) -> Result<Option<Artifact>, WorkflowError> {
    let NodeFact::Started(first) = &records[0].fact else {
        return Err(WorkflowError::CorruptStoredState(
            "missing root start".into(),
        ));
    };
    let root = first
        .root
        .as_deref()
        .ok_or_else(|| WorkflowError::CorruptStoredState("missing root".into()))?;
    let end = records
        .iter()
        .position(|r| r.fact.terminal_state().is_some())
        .ok_or_else(|| WorkflowError::CorruptStoredState("missing terminal fact".into()))?;
    let records = &records[..=end];
    if let Some(other) = records.iter().find(|record| record.meta.tree_id != tree_id) {
        return Err(WorkflowError::CorruptStoredState(format!(
            "node fact belongs to tree {} instead of {tree_id}",
            other.meta.tree_id
        )));
    }
    let mut selected = None;
    for (index, start) in records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.meta.node_name == display_name && matches!(r.fact, NodeFact::Started(_)))
    {
        let id = &start.meta.node_execution_id;
        let mut scope = HashSet::from([id]);
        let mut aggregate = ExecutionTree::restore_without_definition(
            tree_id,
            root,
            start.timestamp_ms as f64 / 1000.0,
        );
        let mut events = Vec::new();
        let mut settled_seq = start.seq;
        for (i, record) in records.iter().enumerate().skip(index) {
            if matches!(record.fact, NodeFact::Started(_))
                && record
                    .meta
                    .parent_id
                    .as_ref()
                    .is_some_and(|p| scope.contains(p))
            {
                scope.insert(&record.meta.node_execution_id);
            }
            if !scope.contains(&record.meta.node_execution_id) && i != end {
                continue;
            }
            if record.meta.node_execution_id == *id {
                events.push(record);
            }
            if matches!(record.fact, NodeFact::ItemDefinitionsCreated(_)) {
                continue;
            }
            let previous = aggregate
                .node_execution(id)
                .map(|n| (n.status, n.completed_at));
            let defer = records
                .get(i + 1)
                .is_some_and(|next| fact_replay::is_submitted_artifact_pair(record, next));
            fact_replay::apply_record(&mut aggregate, record, defer)
                .map_err(WorkflowError::CorruptStoredState)?;
            if i > index && fact_replay::is_submitted_artifact_pair(&records[i - 1], record) {
                aggregate
                    .derive_session_settlement(
                        &record.meta.node_execution_id,
                        record.timestamp_ms as f64 / 1000.0,
                    )
                    .map_err(WorkflowError::CorruptStoredState)?;
            }
            if aggregate
                .node_execution(id)
                .map(|n| (n.status, n.completed_at))
                != previous
            {
                settled_seq = record.seq;
            }
        }
        if let Some(node) = aggregate.node_execution(id).cloned() {
            select_artifact(
                &mut selected,
                NodeArtifact { node, settled_seq },
                &events,
                None,
            )?;
        }
    }
    Ok(selected.map(|(_, artifact)| artifact))
}

fn matching_definitions(
    tree_id: &str,
    workflow: &ResolvedWorkflowDefinition,
    display_name: &str,
) -> Result<Vec<NodeDefinitionId>, WorkflowError> {
    let ids = workflow.ids_by_display_name(display_name);
    if ids.is_empty() {
        return Err(WorkflowError::validation(format!(
            "node '{display_name}' is not defined in workflow execution '{tree_id}'"
        )));
    }
    Ok(ids)
}

fn derive_artifact(
    query: Option<ArtifactQuery>,
    definitions: &[NodeDefinitionId],
) -> Result<Option<Artifact>, WorkflowError> {
    let Some(query) = query else {
        return Ok(None);
    };
    let mut selected = None;
    for start in &query.starts {
        let Some(id) = definition_id(start).filter(|id| definitions.contains(id)) else {
            continue;
        };
        let Some(output) = query.node_artifact(start, i64::MAX)? else {
            continue;
        };
        let events = &query.by_node[start.meta.node_execution_id.as_str()];
        select_artifact(&mut selected, output, events, query.workflow.node(id))?;
    }
    Ok(selected.map(|(_, a)| a))
}

fn select_artifact(
    selected: &mut Option<(i64, Artifact)>,
    output: NodeArtifact,
    events: &[&NodeFactRecord],
    definition: Option<&ResolvedNodeDefinition>,
) -> Result<(), WorkflowError> {
    let produced = events.iter().rev().find_map(|record| match &record.fact {
        NodeFact::ArtifactProduced(fact)
            if fact.contract.is_some()
                || record.meta.kind == crate::domain::workflow::NodeKindName::Command =>
        {
            Some((*record, fact))
        }
        _ => None,
    });
    let value = if let Some((_, fact)) = produced {
        match output.node.inheritance.own_worktree() {
            Some(worktree) if matches!(fact.value, WorkflowValue::Object(_)) => {
                worktree.with_artifact(Some(fact.value.clone()))
            }
            Some(_) => {
                return Err(WorkflowError::CorruptStoredState(
                    "isolated artifact must be an object".into(),
                ))
            }
            None => fact.value.clone(),
        }
    } else if let Some(value) = output.node.artifact {
        value
    } else {
        return Ok(());
    };
    let submitted = events.iter().rev().find(|r| {
        matches!(
            r.fact,
            NodeFact::ArtifactProduced(_) | NodeFact::SubmitReceived(_)
        )
    });
    let seq = submitted.map_or(output.settled_seq, |r| r.seq);
    if selected
        .as_ref()
        .is_some_and(|(previous, _)| *previous > seq)
    {
        return Ok(());
    }
    let produced_at = produced.map_or_else(
        || output.node.completed_at.unwrap_or(output.node.started_at),
        |(record, _)| record.timestamp_ms as f64 / 1000.0,
    );
    let contract = events
        .iter()
        .rev()
        .find_map(|r| match &r.fact {
            NodeFact::ArtifactProduced(a) => a.contract.clone(),
            _ => None,
        })
        .or_else(|| definition.and_then(|d| d.artifact.clone()));
    let request_id = events.iter().rev().find_map(|r| match &r.fact {
        NodeFact::ArtifactProduced(a) => a.request_id.clone(),
        NodeFact::SubmitReceived(a) => a.request_id.clone(),
        _ => None,
    });
    *selected = Some((
        seq,
        Artifact {
            node_name: output.node.node_name,
            contract,
            value,
            produced_at,
            submitted_at: submitted.map(|r| r.timestamp_ms as f64 / 1000.0),
            request_id,
        },
    ));
    Ok(())
}

impl<'a> ArtifactQuery<'a> {
    /// 事実を NodeExecution ごと・親スコープごとに索引する。
    ///
    /// 定義は、どれも `workflow` から ID で引く。item ごとの定義も引ける。
    /// 親スコープが子を持つ定義かは、親の started が持つ定義の ID で引いて確かめる。
    /// 最初の事実が無いときは None を返す。事実を索引できないときは、その理由を文言に持つ
    /// `WorkflowError::CorruptStoredState` で失敗する。
    fn new(
        tree_id: &str,
        records: &'a [NodeFactRecord],
        workflow: ResolvedWorkflowDefinition,
    ) -> Result<Option<Self>, WorkflowError> {
        let Some(first) = records.first() else {
            return Ok(None);
        };
        let NodeFact::Started(started) = &first.fact else {
            return Err(WorkflowError::CorruptStoredState(format!(
                "tree {tree_id} does not begin with a started fact"
            )));
        };
        let Some(root) = started.root.as_deref() else {
            return Err(WorkflowError::CorruptStoredState(format!(
                "tree {tree_id} root started carries no tree root fact"
            )));
        };
        let terminal = records
            .iter()
            .find(|record| record.fact.terminal_state().is_some());
        let mut query = Self {
            workflow,
            root,
            terminal,
            archive_records: Vec::new(),
            starts: Vec::new(),
            by_node: HashMap::new(),
            children: HashMap::new(),
            submitted_artifact_sequences: records
                .windows(2)
                .filter(|pair| fact_replay::is_submitted_artifact_pair(&pair[0], &pair[1]))
                .map(|pair| pair[1].seq)
                .collect(),
        };
        for record in records {
            if record.meta.tree_id != tree_id {
                return Err(WorkflowError::CorruptStoredState(format!(
                    "node fact belongs to tree {} instead of {tree_id}",
                    record.meta.tree_id
                )));
            }
            if query
                .terminal
                .is_some_and(|terminal| record.seq > terminal.seq)
            {
                continue;
            }
            if record.meta.parent_id.is_none()
                && matches!(
                    record.fact,
                    NodeFact::ArchiveRequested(_) | NodeFact::RestoreRequested
                )
            {
                query.archive_records.push(record);
            }
            if let NodeFact::Started(started) = &record.fact {
                if let Some(parent) = &started.parent {
                    if !query
                        .by_node
                        .get(parent.parent_id.as_str())
                        .and_then(|records| records.first())
                        .is_some_and(|record| {
                            definition_id(record)
                                .and_then(|id| query.workflow.node(id))
                                .is_some_and(ResolvedNodeDefinition::has_child_executions)
                        })
                    {
                        return Err(WorkflowError::CorruptStoredState(format!(
                            "parent scope '{}' has not started",
                            parent.parent_id
                        )));
                    }
                    query
                        .children
                        .entry(parent.parent_id.as_str())
                        .or_default()
                        .push(record);
                }
                query.starts.push(record);
            }
            query
                .by_node
                .entry(record.meta.node_execution_id.as_str())
                .or_default()
                .push(record);
        }
        Ok(Some(query))
    }

    /// `start` の NodeExecution が `before` より前の事実で確定させた Artifact を導く。
    ///
    /// 定義は `start` の started が持つ定義の ID で引く。
    /// 事実から Artifact を導けないときは、その理由を文言に持つ `WorkflowError::CorruptStoredState` で失敗する。
    fn node_artifact(
        &self,
        start: &NodeFactRecord,
        before: i64,
    ) -> Result<Option<NodeArtifact>, WorkflowError> {
        let definition = definition_id(start)
            .and_then(|id| self.workflow.node(id))
            .ok_or_else(|| {
                WorkflowError::CorruptStoredState("missing started definition".into())
            })?;
        if definition.kind_name() != start.meta.kind {
            return Ok(None);
        }
        if definition.has_child_executions() {
            return self.composite_artifact(start, definition, before);
        }
        let records: Vec<_> = self.by_node[start.meta.node_execution_id.as_str()]
            .iter()
            .copied()
            .filter(|record| record.seq < before)
            .collect();
        Ok(fact_replay::fold_leaf_artifact(
            self.root,
            &self.workflow,
            &records,
            &self.submitted_artifact_sequences,
        )
        .map_err(WorkflowError::CorruptStoredState)?
        .map(|(node, settled_seq)| NodeArtifact { node, settled_seq }))
    }

    /// 合成子の NodeExecution の Artifact を、子の事実と子の Artifact を順に再生して導く。
    ///
    /// 子が子を持つ定義かは、子の started が持つ定義の ID で引いて決める。
    /// 子の事実か子の Artifact を再生できないときは、その理由を文言に持つ
    /// `WorkflowError::CorruptStoredState` で失敗する。
    fn composite_artifact(
        &self,
        start: &NodeFactRecord,
        definition: &ResolvedNodeDefinition,
        before: i64,
    ) -> Result<Option<NodeArtifact>, WorkflowError> {
        enum Observation<'a> {
            Fact(&'a NodeFactRecord),
            Child(Box<NodeArtifact>),
        }
        impl Observation<'_> {
            fn order(&self) -> (i64, u8) {
                match self {
                    Self::Fact(record) => (record.seq, 0),
                    Self::Child(child) => (child.settled_seq, 1),
                }
            }
        }
        let id = start.meta.node_execution_id.as_str();
        let mut observations: Vec<_> = self.by_node[id]
            .iter()
            .copied()
            .filter(|record| record.seq > start.seq && record.seq < before)
            .map(Observation::Fact)
            .collect();
        for child in self
            .children
            .get(id)
            .into_iter()
            .flatten()
            .copied()
            .filter(|child| child.seq < before)
        {
            if definition_id(child)
                .and_then(|id| self.workflow.node(id))
                .is_some_and(ResolvedNodeDefinition::has_child_executions)
            {
                observations.push(Observation::Fact(child));
                if let Some(output) = self.node_artifact(child, before)? {
                    observations.push(Observation::Child(Box::new(output)));
                }
            } else {
                observations.extend(
                    self.by_node[child.meta.node_execution_id.as_str()]
                        .iter()
                        .copied()
                        .filter(|record| record.seq < before)
                        .map(Observation::Fact),
                );
            }
        }
        observations.extend(
            self.archive_records
                .iter()
                .copied()
                .filter(|record| record.seq > start.seq && record.seq < before)
                .map(Observation::Fact),
        );
        observations.sort_by_key(Observation::order);
        observations.dedup_by_key(|observation| observation.order());
        let items = definition
            .fanout()
            .map(|spec| self.fanout_items(start, spec))
            .transpose()?
            .flatten();
        let mut aggregate =
            fact_replay::restore_artifact_scope(self.root, start, &definition.id, &self.workflow)
                .map_err(WorkflowError::CorruptStoredState)?;
        aggregate
            .replay_artifact_scope(start, items)
            .map_err(WorkflowError::CorruptStoredState)?;
        let mut settled_seq = start.seq;
        for (index, observation) in observations.iter().enumerate() {
            let previous = aggregate
                .node_execution(&start.meta.node_execution_id)
                .map(|node| (node.status, node.completed_at));
            match observation {
                Observation::Fact(record) => {
                    if matches!(record.fact, NodeFact::ItemDefinitionsCreated(_)) {
                        continue;
                    }
                    if matches!(record.fact, NodeFact::Started(_)) {
                        aggregate
                            .derive_empty_isolated_fanouts(None)
                            .map_err(WorkflowError::CorruptStoredState)?;
                        aggregate
                            .replay_artifact_child_start(record)
                            .map_err(WorkflowError::CorruptStoredState)?;
                    } else {
                        let defer = observations.get(index + 1).is_some_and(|next| {
                            matches!(next, Observation::Fact(next) if
                                self.submitted_artifact_sequences.contains(&next.seq)
                                    && fact_replay::is_submitted_artifact_pair(record, next))
                        });
                        fact_replay::apply_record(&mut aggregate, record, defer)
                            .map_err(WorkflowError::CorruptStoredState)?;
                        if self.submitted_artifact_sequences.contains(&record.seq) {
                            aggregate
                                .derive_session_settlement(
                                    &record.meta.node_execution_id,
                                    record.timestamp_ms as f64 / 1000.0,
                                )
                                .map_err(WorkflowError::CorruptStoredState)?;
                        }
                    }
                }
                Observation::Child(child) => {
                    aggregate
                        .derive_artifact_child_settlement(&child.node)
                        .map_err(WorkflowError::CorruptStoredState)?;
                }
            }
            if aggregate
                .node_execution(&start.meta.node_execution_id)
                .map(|node| (node.status, node.completed_at))
                != previous
            {
                settled_seq = observation.order().0;
            }
        }
        aggregate
            .derive_empty_isolated_fanouts(None)
            .map_err(WorkflowError::CorruptStoredState)?;
        Ok(aggregate
            .node_execution(&start.meta.node_execution_id)
            .cloned()
            .map(|node| NodeArtifact { node, settled_seq }))
    }

    /// Fanout の展開に使う items を決める。
    ///
    /// `items` が Artifact の field なら、同じ親スコープの中で `start` より前に始まった、
    /// 供給元の定義を実行した NodeExecution の Artifact から取る。
    /// 供給元の Artifact を導けないときは、その理由を文言に持つ `WorkflowError::CorruptStoredState` で失敗する。
    fn fanout_items(
        &self,
        start: &NodeFactRecord,
        spec: &ResolvedFanoutSpec,
    ) -> Result<Option<Vec<crate::domain::workflow::WorkflowValue>>, WorkflowError> {
        match &spec.items {
            None => Ok(None),
            Some(ResolvedItemsSource::Literal(items)) => Ok(Some(items.clone())),
            Some(ResolvedItemsSource::ArtifactField { node, field_path }) => {
                let source = start
                    .meta
                    .parent_id
                    .as_ref()
                    .and_then(|parent| self.children.get(parent.as_str()))
                    .and_then(|children| {
                        children.iter().rev().find(|candidate| {
                            candidate.seq < start.seq && definition_id(candidate) == Some(node)
                        })
                    });
                let value = source
                    .map(|source| self.node_artifact(source, start.seq))
                    .transpose()?
                    .flatten()
                    .and_then(|output| output.node.artifact);
                value
                    .as_ref()
                    .and_then(|value| reference::resolve_value_at_path(value, field_path))
                    .and_then(WorkflowValue::as_list)
                    .map(<[_]>::to_vec)
                    .map(Some)
                    .ok_or_else(|| {
                        WorkflowError::CorruptStoredState(format!(
                            "fanout items source '{node}.{}' is unavailable or not an array",
                            field_path.as_string()
                        ))
                    })
            }
        }
    }
}

#[cfg(test)]
#[path = "artifact_query_test.rs"]
mod artifact_query_tests;
