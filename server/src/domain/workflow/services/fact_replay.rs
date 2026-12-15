//! 純粋事実ログ（node_events）からの実行木の導出（tree fold）。
//!
//! 終端状態は事実から復元し、Node の公開情報には解釈可能な保存定義を使う。
//! 進行規則は live 経路と aggregate の derive 系メソッドを共有する。

use crate::domain::workflow::NodeExecutionId;
use std::collections::HashMap;

use crate::domain::workflow::entities::workflow_execution::{
    ExecutionTree as ExecutionTreeAggregate, ExecutionTreeRestore, RuntimeNodeExecution,
    WorkflowDefaults,
};
use crate::domain::workflow::{
    NodeDefinitionId, NodeFact, NodeFactRecord, NodeKindName, ResolvedWorkflowDefinition,
    TreeRootFact,
};

#[cfg(test)]
#[path = "fact_replay_test.rs"]
mod fact_replay_tests;

/// fold の結果: 導出された実行木の状態。
///
/// 読み込めない実行木では、`aggregate` が「読み込めない」状態になり、`root` が所属の情報を持つ。
/// ほかの項目は空である。
#[derive(Debug, Clone, PartialEq)]
pub struct FoldedTree {
    pub aggregate: ExecutionTreeAggregate,
    /// root started に記録された木の実行構成。
    pub root: TreeRootFact,
    pub runtime_failure_reasons: HashMap<NodeExecutionId, String>,
}

/// 1 tree 分の事実行列から実行木の状態を導出する。
///
/// 空の行列は「木は存在しない」。
///
/// 事実の並びから状態を導けない行列は、理由が `UnreadableReason::StateUnderivable` の
/// 読み込めない実行木になる。その実行木には、root の archive / restore の事実を反映する。
///
/// 最初の事実が started でない行列と、最初の事実が所属の情報を持たない行列は、失敗を返す。
/// 属する worktree が分からず、実行木を作れないためである。
pub fn fold_execution_tree(
    tree_id: &str,
    records: &[NodeFactRecord],
) -> Result<Option<FoldedTree>, String> {
    Ok(fold_all(tree_id, records, &observe_nothing)?.map(|(_, folded, ())| folded))
}

/// 実行木の事実を 1 件反映するたびに呼ぶ関数。反映した事実と、反映した後の実行木の接続を結び付けた値
/// （`ReplayedFact`）を渡す。
///
/// 実行木と同じ事実の走査から、別の状態 `S`（Session の状態）を導くときに使う。接続は実行木が 1 度だけ
/// 反映し、呼ばれる側は、その接続を引く。呼ばれる側が、接続を事実から導き直すことは無い。
pub type ObserveReplayedFact<'a, S> = &'a dyn Fn(&mut S, crate::domain::workflow::ReplayedFact<'_>);

fn observe_nothing(_: &mut (), _: crate::domain::workflow::ReplayedFact<'_>) {}

/// 1 tree の事実を 1 件ずつ受け取って進める fold。
///
/// 全件からの導出（[`fold_execution_tree`]）と、追記された事実だけを足す読み取りが
/// 同じ規則を通る。
/// 導くのは実行木の状態だけである。Session の状態は導かない。Session の状態は、agent_session の
/// `TreeSessionFacts` が、同じ事実から導く。
#[derive(Debug, Clone)]
pub struct TreeFold {
    tree_id: String,
    /// 確定した事実までを適用した状態。読み出しは [`TreeFold::view`] を通す。
    folded: FoldedTree,
    terminal_seen: bool,
    /// 次の事実が対の Artifact かどうかで決着の時点が変わるため、適用を保留している Submit。
    pending_submit: Option<NodeFactRecord>,
}

impl TreeFold {
    /// 全件を読んで、fold の状態とその時点の実行木を作る。木が存在しなければ None。
    ///
    /// 状態を導けない行列と、失敗を返す行列の扱いは [`fold_execution_tree`] と同じである。
    /// 反映した事実を 1 件ずつ `observe` に渡して導いた状態 `S` も返す。`S` は [`Default`] の値から始める。
    /// 読み込めない実行木では、その値のままである。
    pub fn from_records_observed<S: Default>(
        tree_id: &str,
        records: &[NodeFactRecord],
        observe: ObserveReplayedFact<'_, S>,
    ) -> Result<Option<(Self, FoldedTree, S)>, String> {
        fold_all(tree_id, records, observe)
    }

    /// 事実 `record` を反映し、反映できたら、反映した結果を、状態 `state` と一緒に `observe` に渡す。
    ///
    /// 渡す値は、実行木が接続に事実を適用した操作（`ExecutionTree::replay_session_connection`）から
    /// 受け取ったものである。
    pub fn push_observed<S>(
        &mut self,
        record: &NodeFactRecord,
        state: &mut S,
        observe: ObserveReplayedFact<'_, S>,
    ) -> Result<(), String> {
        let replayed = self.push_replayed(record)?;
        observe(state, replayed);
        Ok(())
    }

    fn start(tree_id: &str, root: TreeRootFact, started_at: f64) -> Self {
        Self {
            tree_id: tree_id.to_string(),
            folded: FoldedTree {
                aggregate: restore_aggregate(tree_id, &root, started_at),
                root,
                runtime_failure_reasons: HashMap::new(),
            },
            terminal_seen: false,
            pending_submit: None,
        }
    }

    /// この事実を足しても全件からの導出と同じ結果にならない場合に true。
    /// 呼び出し側はその tree を最初から読み直す。
    ///
    /// 読み込めない実行木の fold では、どの事実でも true を返す。
    pub fn requires_restart(&self, record: &NodeFactRecord) -> bool {
        self.folded.aggregate.unreadable_reason().is_some()
            || record.meta.parent_id.is_none()
                && matches!(
                    &record.fact,
                    NodeFact::RepositoryRootObserved(repository_root)
                        if self.folded.root.repository_root.as_ref() != Some(repository_root)
                )
    }

    /// 事実 `record` を反映し、接続に事実を適用した結果を返す。
    ///
    /// 接続の事実（`SessionAttached`、`SessionInherited`）が記録した接続は、最後に
    /// `ExecutionTree::replay_session_connection` で適用する。終端の後でも適用する。実行木を読み込まずに
    /// Session の状態を導く経路（`TreeSessionFacts`）は終端を見ないので、同じ事実から同じ接続にする。
    fn push_replayed<'a>(
        &'a mut self,
        record: &'a NodeFactRecord,
    ) -> Result<crate::domain::workflow::ReplayedFact<'a>, String> {
        let tree_id = self.tree_id.as_str();
        if record.meta.tree_id != tree_id {
            return Err(format!(
                "node fact belongs to tree {} instead of {tree_id}",
                record.meta.tree_id
            ));
        }
        self.folded.aggregate.record_replayed_fact(record);
        let before_terminal = !self.terminal_seen;
        let follows_submit = match self.pending_submit.take() {
            Some(submit) => {
                let pair = is_submitted_artifact_pair(&submit, record);
                apply_record(&mut self.folded.aggregate, &submit, pair)
                    .map_err(|reason| format!("tree {tree_id} seq {}: {reason}", submit.seq))?;
                pair
            }
            None => false,
        };
        // archive / restore は木の終端後にだけ起きる事実なので終端の打ち切りから外す。
        let tree_archive = matches!(
            record.fact,
            NodeFact::ArchiveRequested(_) | NodeFact::RestoreRequested
        );
        // 中止の後に Session の起動の準備の失敗が観測されることがあるため、終端の後でも記録する。
        if let (NodeKindName::Session, NodeFact::RuntimeFailureObserved(failure)) =
            (record.meta.kind, &record.fact)
        {
            self.folded.runtime_failure_reasons.insert(
                record.meta.node_execution_id.clone(),
                failure.reason.clone(),
            );
        }
        if before_terminal || tree_archive {
            match (record.meta.kind, &record.fact) {
                (NodeKindName::Command, NodeFact::RuntimeFailureObserved(failure)) => {
                    self.folded.runtime_failure_reasons.insert(
                        record.meta.node_execution_id.clone(),
                        failure.reason.clone(),
                    );
                }
                (NodeKindName::Command, NodeFact::CommandSpawned(_))
                | (NodeKindName::Session, NodeFact::SessionAttached(_)) => {
                    self.folded
                        .runtime_failure_reasons
                        .remove(&record.meta.node_execution_id);
                }
                _ => {}
            }
            if let NodeFact::ArtifactProduced(fact) = &record.fact {
                if let Some(contract) = &fact.contract {
                    self.folded.aggregate.record_replayed_artifact_contract(
                        &record.meta.node_execution_id,
                        contract,
                    );
                }
            }
            if matches!(record.fact, NodeFact::SubmitReceived(_)) {
                self.pending_submit = Some(record.clone());
            } else {
                apply_except_connection(&mut self.folded.aggregate, record, false)
                    .map_err(|reason| format!("tree {tree_id} seq {}: {reason}", record.seq))?;
            }
        }
        if follows_submit {
            self.folded
                .aggregate
                .derive_session_settlement(&record.meta.node_execution_id, timestamp_of(record))
                .map_err(|reason| format!("tree {tree_id} seq {}: {reason}", record.seq))?;
        }
        if record.fact.terminal_state().is_some() {
            self.terminal_seen = true;
        }
        self.folded
            .aggregate
            .replay_session_connection(record, timestamp_of(record))
            .map_err(|reason| format!("tree {tree_id} seq {}: {reason}", record.seq))
    }

    /// 現時点の実行木の状態。未確定の末尾は読み出し用の複製にだけ適用する。
    pub fn view(&self) -> Result<FoldedTree, String> {
        let mut folded = self.folded.clone();
        if let Some(submit) = &self.pending_submit {
            apply_record(&mut folded.aggregate, submit, false)
                .map_err(|reason| format!("tree {} seq {}: {reason}", self.tree_id, submit.seq))?;
        }
        if !self.terminal_seen {
            folded.aggregate.derive_empty_isolated_fanouts(None)?;
        }
        Ok(folded)
    }
}

fn fold_all<S: Default>(
    tree_id: &str,
    records: &[NodeFactRecord],
    observe: ObserveReplayedFact<'_, S>,
) -> Result<Option<(TreeFold, FoldedTree, S)>, String> {
    #[cfg(any(test, feature = "test-support"))]
    TREE_FOLDS.with(|count| count.set(count.get() + 1));
    let result = fold_records_from_start(tree_id, records, observe)?;
    #[cfg(any(test, feature = "test-support"))]
    if let Some((_, folded, _)) = &result {
        assert_appending_matches_full_fold(tree_id, records, folded);
    }
    Ok(result)
}

/// 全件から fold する。決めることは [`fold_execution_tree`] の Doc コメントにある。
fn fold_records_from_start<S: Default>(
    tree_id: &str,
    records: &[NodeFactRecord],
    observe: ObserveReplayedFact<'_, S>,
) -> Result<Option<(TreeFold, FoldedTree, S)>, String> {
    for record in records {
        if record.meta.tree_id != tree_id {
            return Err(format!(
                "node fact belongs to tree {} instead of {tree_id}",
                record.meta.tree_id
            ));
        }
    }
    let Some(first) = records.first() else {
        return Ok(None);
    };
    let NodeFact::Started(started) = &first.fact else {
        return Err(format!("tree {tree_id} does not begin with a started fact"));
    };
    let Some(root) = started.root.as_deref() else {
        return Err(format!(
            "tree {tree_id} root started carries no tree root fact"
        ));
    };
    if !TreeRootFact::valid_worktree_path(&root.worktree_path)
        || root.workspace_identity.trim().is_empty()
    {
        return Err(format!("tree {tree_id} has no root workspace"));
    }
    let unreadable = || {
        let mut fold = TreeFold::start(tree_id, root.without_definition(), timestamp_of(first));
        fold.folded.aggregate = ExecutionTreeAggregate::restore_unreadable(
            tree_id,
            root,
            timestamp_of(first),
            crate::domain::workflow::UnreadableReason::StateUnderivable,
        );
        for record in records {
            fold.folded.aggregate.record_replayed_fact(record);
        }
        for record in records.iter().filter(|r| r.meta.parent_id.is_none()) {
            match &record.fact {
                NodeFact::ArchiveRequested(fact) => {
                    fold.folded.aggregate.replay_archive(Some(fact.clone()))
                }
                NodeFact::RestoreRequested => fold.folded.aggregate.replay_archive(None),
                _ => {}
            }
        }
        let view = fold.folded.clone();
        (fold, view, S::default())
    };
    let mut root = root.clone();

    for record in records {
        if record.meta.parent_id.is_none() {
            if let NodeFact::RepositoryRootObserved(repository_root) = &record.fact {
                match &root.repository_root {
                    Some(existing) if existing != repository_root => {
                        return Ok(Some(unreadable()));
                    }
                    _ => root.repository_root = Some(repository_root.clone()),
                }
            }
        }
    }

    let terminal = records
        .iter()
        .any(|record| record.fact.terminal_state().is_some());
    match fold_records(tree_id, records, root.clone(), terminal, observe) {
        Err(_) if terminal && root.definition.is_some() => fold_records(
            tree_id,
            records,
            root.without_definition(),
            terminal,
            observe,
        ),
        result => result,
    }
    .or_else(|_| Ok(unreadable()))
    .map(Some)
}

fn fold_records<S: Default>(
    tree_id: &str,
    records: &[NodeFactRecord],
    root: TreeRootFact,
    terminal: bool,
    observe: ObserveReplayedFact<'_, S>,
) -> Result<(TreeFold, FoldedTree, S), String> {
    if !terminal && root.definition.is_none() {
        return Err("non-terminal execution requires a workflow definition".into());
    }
    let mut fold = TreeFold::start(tree_id, root, timestamp_of(&records[0]));
    let mut state = S::default();
    for record in records {
        fold.push_observed(record, &mut state, observe)?;
    }
    let folded = fold.view()?;
    Ok((fold, folded, state))
}

/// どの位置で区切っても、途中まで fold してから残りを足した結果が全件 fold と一致する。
#[cfg(any(test, feature = "test-support"))]
fn assert_appending_matches_full_fold(
    tree_id: &str,
    records: &[NodeFactRecord],
    full: &FoldedTree,
) {
    for split in 1..records.len() {
        let Ok(Some((mut fold, _, ()))) =
            fold_records_from_start(tree_id, &records[..split], &observe_nothing)
        else {
            continue;
        };
        let appended = records[split..].iter().try_for_each(|record| {
            if fold.requires_restart(record) {
                return Err(());
            }
            fold.push_observed(record, &mut (), &observe_nothing)
                .map_err(|_| ())
        });
        if appended.is_err() {
            continue;
        }
        let Ok(view) = fold.view() else { continue };
        assert_eq!(
            &view,
            full,
            "appending facts after seq {} must match the full fold",
            records[split - 1].seq
        );
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TREE_FOLDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// この thread で、事実を最初から fold した回数。
#[cfg(any(test, feature = "test-support"))]
pub fn tree_fold_count() -> usize {
    TREE_FOLDS.with(std::cell::Cell::get)
}

#[cfg(any(test, feature = "test-support"))]
pub fn without_tree_fold<T>(read: impl FnOnce() -> T) -> T {
    let before = TREE_FOLDS.with(std::cell::Cell::get);
    let result = read();
    assert_eq!(
        TREE_FOLDS.with(std::cell::Cell::get),
        before,
        "output must not reconstruct the execution tree"
    );
    result
}

pub(super) fn is_submitted_artifact_pair(
    submit: &NodeFactRecord,
    artifact: &NodeFactRecord,
) -> bool {
    matches!(submit.fact, NodeFact::SubmitReceived(_))
        && matches!(artifact.fact, NodeFact::ArtifactProduced(_))
        && submit.meta.node_execution_id == artifact.meta.node_execution_id
}

fn timestamp_of(record: &NodeFactRecord) -> f64 {
    record.timestamp_ms as f64 / 1000.0
}

fn restore_aggregate(
    tree_id: &str,
    root: &TreeRootFact,
    started_at: f64,
) -> ExecutionTreeAggregate {
    let Some(workflow) = &root.definition else {
        return ExecutionTreeAggregate::restore_without_definition(tree_id, root, started_at);
    };
    ExecutionTreeAggregate::restore_runtime(ExecutionTreeRestore {
        workflow_defaults: WorkflowDefaults,
        worktree_path: root.worktree_path.clone(),
        workspace_identity: root.workspace_identity.clone(),
        repository_root: root.repository_root.clone(),
        launched_as: root.launched_as,
        started_at,
        updated_at: started_at,
        request: (!root.request.is_empty()).then(|| root.request.clone()),
        ..ExecutionTreeRestore::started(tree_id.to_string(), workflow.clone())
    })
}

/// 事実 1 件を集約に反映する。
///
/// 定義を引く必要がある事実（Command の終了の承認要否、Artifact の確定先）では、
/// 事実の NodeExecution が実行する定義の ID で引く。
/// `NodeFact::ItemDefinitionsCreated` は `ExecutionTree::replay_item_definitions_created` に渡す。
/// Session の接続と引き継ぎの事実は、`ExecutionTree::replay_session_connection` に渡す。
/// 実行木の NodeExecution どうしの接続として成り立たない事実では、その理由で失敗する。
pub(super) fn apply_record(
    aggregate: &mut ExecutionTreeAggregate,
    record: &NodeFactRecord,
    defer_submit_settlement: bool,
) -> Result<(), String> {
    apply_except_connection(aggregate, record, defer_submit_settlement)?;
    aggregate
        .replay_session_connection(record, timestamp_of(record))
        .map(|_| ())
        .map_err(|reason| reason.to_string())
}

/// 事実 1 件を、Session の接続を除いて集約に反映する。
///
/// 接続の事実が記録した接続は、呼び出し側が `ExecutionTree::replay_session_connection` で適用する。
/// 適用した結果を受け取る実行木の fold（`TreeFold`）が、直接呼ぶ。ほかは [`apply_record`] を通す。
fn apply_except_connection(
    aggregate: &mut ExecutionTreeAggregate,
    record: &NodeFactRecord,
    defer_submit_settlement: bool,
) -> Result<(), String> {
    use crate::domain::workflow::entities::workflow_execution::TransitionOutcome;
    use crate::domain::workflow::{services::transition, NodeCompletionSignal};
    if !matches!(
        record.fact,
        NodeFact::ArchiveRequested(_) | NodeFact::RestoreRequested
    ) {
        aggregate.derive_empty_isolated_fanouts(
            matches!(record.fact, NodeFact::RuntimeFailureObserved(_))
                .then_some(record.meta.node_execution_id.as_str()),
        )?;
    }
    let id = &record.meta.node_execution_id;
    let timestamp = timestamp_of(record);
    match &record.fact {
        NodeFact::Started(started) => {
            aggregate.replay_started_fact(&record.meta, started, timestamp)
        }
        NodeFact::ItemDefinitionsCreated(_) if aggregate.workflow.is_none() => Ok(()),
        NodeFact::ItemDefinitionsCreated(records) => aggregate
            .replay_item_definitions_created(id, records)
            .map_err(|e| e.to_string()),
        NodeFact::SessionAttached(_) | NodeFact::SessionInherited(_) => Ok(()),
        NodeFact::CommandSpawned(fact) => {
            let _ = aggregate.record_node_display_command(
                id,
                fact.display_command.clone(),
                fact.shell.clone(),
                fact.cwd.clone(),
                timestamp,
            );
            Ok(())
        }
        NodeFact::ProcessExited(fact) => match record.meta.kind {
            NodeKindName::Command => match fact.exit_code {
                Some(0) => {
                    if fact.result_summary.is_some() {
                        let _ = aggregate.record_pending_result(
                            id,
                            fact.result_summary.clone(),
                            None,
                            None,
                            None,
                            timestamp,
                        );
                    }
                    if aggregate
                        .node_execution(id)
                        .and_then(|n| aggregate.node_definition(&n.definition_id))
                        .map(transition::decide_completion_disposition)
                        == Some(transition::CompletionDisposition::RequestApproval)
                    {
                        let _ = aggregate.mark_node_waiting_approval(id, timestamp);
                        Ok(())
                    } else {
                        aggregate.derive_leaf_completed(id, timestamp)
                    }
                }
                Some(_) | None => Ok(()),
            },
            NodeKindName::Session | NodeKindName::Fanout | NodeKindName::Sequence => Ok(()),
        },
        NodeFact::RuntimeFailureObserved(_) | NodeFact::RepositoryRootObserved(_) => Ok(()),
        NodeFact::SubmitReceived(_) => {
            let _ = aggregate.record_node_completion_signal(
                id,
                NodeCompletionSignal::Submit,
                timestamp,
            );
            if defer_submit_settlement {
                Ok(())
            } else {
                aggregate.derive_session_settlement(id, timestamp)
            }
        }
        NodeFact::StopReceived(_) if !aggregate.is_active() => Ok(()),
        NodeFact::StopReceived(fact) => {
            if fact.result_summary.is_some() || fact.token_usage.is_some() {
                let _ = aggregate.record_pending_result(
                    id,
                    fact.result_summary.clone(),
                    None,
                    None,
                    fact.token_usage.clone(),
                    timestamp,
                );
            }
            let _ =
                aggregate.record_node_completion_signal(id, NodeCompletionSignal::Stop, timestamp);
            aggregate.derive_session_settlement(id, timestamp)
        }
        NodeFact::ArtifactProduced(fact) => {
            let _ = aggregate.replay_artifact_produced(
                id,
                &record.meta.node_name,
                fact.contract.clone(),
                fact.value.clone(),
                timestamp,
            );
            Ok(())
        }
        NodeFact::DelegateResultInjected(child_execution_id) => {
            let injection =
                crate::domain::workflow::entities::workflow_execution::DelegateInjection {
                    node_execution_id: id.clone(),
                    child_execution_id: child_execution_id.clone(),
                };
            aggregate
                .record_delegate_injected(&injection, timestamp)
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        NodeFact::ApprovalGranted(_) => aggregate.derive_approval_completion(id, timestamp),
        NodeFact::RetryRequested => {
            let _ = aggregate.request_node_retry(id, timestamp);
            Ok(())
        }
        NodeFact::ResumeRequested => Ok(()),
        NodeFact::StandaloneSessionNodeCompleted => {
            match aggregate.complete_standalone_session_node(id, timestamp) {
                TransitionOutcome::Applied | TransitionOutcome::AlreadyApplied => Ok(()),
                outcome => Err(format!(
                    "standalone session node completion failed: {outcome:?}"
                )),
            }
        }
        NodeFact::ExecutionCompleted => {
            aggregate.replay_terminal_fact(&record.fact, timestamp);
            Ok(())
        }
        NodeFact::AgentActivityObserved(_)
        | NodeFact::SessionContinuationAdmitted(_)
        | NodeFact::SessionNodeRenamed(_)
        | NodeFact::ProviderSessionTitleObserved(_) => Ok(()),
        NodeFact::ArchiveRequested(fact) => {
            if record.meta.parent_id.is_none() {
                aggregate.replay_archive(Some(fact.clone()));
            }
            Ok(())
        }
        NodeFact::RestoreRequested => {
            if record.meta.parent_id.is_none() {
                aggregate.replay_archive(None);
            }
            Ok(())
        }
    }
}

/// Artifact を導くために、定義 `definition` から実行を始める集約を作る。
///
/// 集約の定義は、`ResolvedWorkflowDefinition::with_entry` で `workflow` の entry を
/// `definition` に替えたものである。Node の定義は `workflow` と同じものを持つ。
/// `definition` が `workflow` に無いときは失敗する。
pub(super) fn restore_artifact_scope(
    root: &TreeRootFact,
    first: &NodeFactRecord,
    definition: &NodeDefinitionId,
    workflow: &ResolvedWorkflowDefinition,
) -> Result<ExecutionTreeAggregate, String> {
    let started_at = timestamp_of(first);
    let mut aggregate = ExecutionTreeAggregate::restore_runtime(ExecutionTreeRestore {
        id: first.meta.tree_id.clone(),
        workflow: workflow.with_entry(definition).map_err(|e| e.to_string())?,
        workflow_defaults: WorkflowDefaults,
        worktree_path: root.worktree_path.clone(),
        workspace_identity: root.workspace_identity.clone(),
        repository_root: root.repository_root.clone(),
        launched_as: root.launched_as,
        started_at,
        updated_at: started_at,
        request: Some(root.request.clone()),
    });
    let _ = aggregate.replay_started();
    Ok(aggregate)
}

/// 葉の NodeExecution の事実から、その Artifact と確定した事実の seq を導く。
///
/// 定義は、最初の started が持つ定義の ID で `workflow` から引く。
/// `workflow` は、実行木の item ごとの定義を加えた後の定義である。
pub(super) fn fold_leaf_artifact(
    root: &TreeRootFact,
    workflow: &ResolvedWorkflowDefinition,
    records: &[&NodeFactRecord],
    submitted_artifact_sequences: &std::collections::HashSet<i64>,
) -> Result<Option<(RuntimeNodeExecution, i64)>, String> {
    let Some(first) = records.first() else {
        return Ok(None);
    };
    let NodeFact::Started(start) = &first.fact else {
        return Err("artifact must begin with a started fact".into());
    };
    let mut aggregate = restore_artifact_scope(root, first, &start.definition_id, workflow)?;
    let mut settled_seq = first.seq;
    for (index, record) in records.iter().enumerate() {
        let previous = aggregate
            .node_executions
            .first()
            .map(|node| (node.status, node.completed_at));
        if let NodeFact::Started(start) = &record.fact {
            aggregate.replay_node_started(
                &record.meta.node_execution_id,
                &start.definition_id,
                &record.meta.node_name,
                record.meta.kind,
                record.meta.attempt,
                None,
                start.inheritance.clone(),
                timestamp_of(record),
            )?;
        } else {
            let defer = records.get(index + 1).is_some_and(|next| {
                is_submitted_artifact_pair(record, next)
                    && submitted_artifact_sequences.contains(&next.seq)
            });
            apply_record(&mut aggregate, record, defer)?;
            if submitted_artifact_sequences.contains(&record.seq) {
                aggregate.derive_session_settlement(
                    &record.meta.node_execution_id,
                    timestamp_of(record),
                )?;
            }
        }
        if aggregate
            .node_executions
            .first()
            .map(|node| (node.status, node.completed_at))
            != previous
        {
            settled_seq = record.seq;
        }
    }
    Ok(aggregate
        .node_executions
        .first()
        .cloned()
        .map(|node| (node, settled_seq)))
}
