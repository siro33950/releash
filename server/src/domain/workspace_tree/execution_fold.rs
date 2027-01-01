//! 実行木と、その実行木が接続している Session の状態を、同じ事実の走査から導く。
//!
//! 実行木の状態は workflow の `TreeFold`、Session の状態は agent_session の `SessionStates` が導く。
//! ここは、事実を両方に渡す順だけを持つ。導出の規則は持たない。
//! NodeExecution と Session の接続は、実行木だけが持つ。行も Session の状態も、実行木の接続を引く。

use std::collections::HashMap;
use std::sync::Arc;

use crate::domain::agent_session::services::{SessionFactsView, SessionStates};
use crate::domain::workflow::services::fact_replay::{FoldedTree, TreeFold};
use crate::domain::workflow::{NodeExecutionId, NodeFactRecord, WorkflowError};

/// 1 本の実行木の状態と、その実行木が接続している Session の状態。
///
/// 実行木の状態と Session の状態は、同じ事実の走査から導いた組である。組を作れるのは
/// [`ExecutionTreeFold`] と、Session の状態を持たない [`Self::unreadable`] だけで、別々に導いた 2 つを
/// 組み合わせることはできない。
#[derive(Debug, Clone, PartialEq)]
pub struct FoldedExecutionTree {
    tree: FoldedTree,
    /// Session の ID ごとの、Session の状態。状態は Session ごとに 1 つだけ持つ。
    /// 値は fold が持つ状態と共有する（`SessionStates::views`）。結果を作るたびに状態を複製しない。
    sessions: HashMap<String, Arc<SessionFactsView>>,
}

impl FoldedExecutionTree {
    /// 読み込めない実行木 `tree` の結果を作る。Session の状態は持たない。行を持たないので、行が引く
    /// 状態も要らない。
    ///
    /// `tree` が読み込めない実行木（`ExecutionTree::unreadable_reason` が値を返す）でなければ None を返す。
    /// 読み込めた実行木の結果は、Session の状態と一緒に [`ExecutionTreeFold`] だけが作る。
    pub fn unreadable(tree: FoldedTree) -> Option<Self> {
        tree.aggregate.unreadable_reason()?;
        Some(Self {
            tree,
            sessions: HashMap::new(),
        })
    }

    /// 実行木の状態。
    pub fn tree(&self) -> &FoldedTree {
        &self.tree
    }

    /// Session の ID ごとの、Session の状態。行の活動と表示名は、行の NodeExecution がいま使っている
    /// Session の状態から引く（[`Self::session_projection_of`]）。読み込めない実行木では空である。
    pub fn sessions(&self) -> &HashMap<String, Arc<SessionFactsView>> {
        &self.sessions
    }

    /// NodeExecution `node_execution_id` が接続している Session の ID と、その状態を返す。
    ///
    /// NodeExecution が接続している Session の ID で引く。同じ Session を接続している NodeExecution は、
    /// どれも同じ状態を得る。NodeExecution が無いとき、Session を接続していないときは None を返す。
    pub fn session_of(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Option<(&str, &SessionFactsView)> {
        let session_id = self.tree.aggregate.connected_session(node_execution_id)?;
        Some((session_id, self.sessions.get(session_id)?.as_ref()))
    }

    /// NodeExecution `node_execution_id` の行に反映する、Session の関わりと状態を返す。
    ///
    /// 関わりは、実行木の接続が決める（`SessionConnections::use_of`）。
    /// いま使っている（`NodeSessionUse::Current`）ときは、その Session の状態（[`Self::sessions`]）から、
    /// 活動、利用者が付けた名前、provider が付けた題を入れた `Current` を返す。Session の状態が無いときは、
    /// 活動を既定の値に、名前と題を None にする。
    /// Session を接続していない NodeExecution には `NotConnected` を、Session を引き継がれた NodeExecution には
    /// `HandedOver` を返す。引き継がれた NodeExecution の行は、その Session の活動も、名前も得ない。
    pub fn session_projection_of(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> super::WorkspaceNodeSessionProjection {
        use super::WorkspaceNodeSessionProjection as Projection;
        use crate::domain::workflow::NodeSessionUse;
        match self
            .tree
            .aggregate
            .session_connections()
            .use_of(node_execution_id)
        {
            NodeSessionUse::NotConnected => Projection::NotConnected,
            NodeSessionUse::HandedOver => Projection::HandedOver,
            NodeSessionUse::Current(session_id) => {
                let facts = self.sessions.get(&session_id);
                Projection::Current {
                    session_id,
                    activity: facts.map(|f| f.activity()).unwrap_or_default(),
                    manual_name: facts.and_then(|f| f.manual_name().map(str::to_owned)),
                    provider_session_title: facts
                        .and_then(|f| f.provider_session_title().map(str::to_owned)),
                }
            }
        }
    }

    /// Session `session_id` の AgentSession の項目を決める（`session_fields_from_facts`）。
    ///
    /// Session の状態は [`Self::sessions`] の値、Session をいま使っている NodeExecution は実行木の接続、
    /// その定義は実行木の NodeExecution の値（`ExecutionTree::started_session_of`）、作業場所は実行木が
    /// 決めた値（`ExecutionTree::started_workplace_of`）を渡す。
    /// 呼び出し元は、別の Session の状態や、別の接続や、別の NodeExecution の作業場所を組み合わせられない。
    /// 項目を決めてよいかと、失敗は `session_fields_from_facts` が決める。
    pub(crate) fn session_fields(
        &self,
        session_id: &str,
        context: &crate::domain::agent_session::services::SessionExecutionContext,
    ) -> Result<
        crate::domain::agent_session::services::DerivedAgentSessionFields,
        crate::domain::agent_session::services::AgentSessionDerivationError,
    > {
        crate::domain::agent_session::services::session_fields_from_facts(
            &self.tree.aggregate.id,
            self.sessions.get(session_id).map(Arc::as_ref),
            context,
            self.tree.aggregate.session_connections(),
            |id| self.tree.aggregate.started_session_of(id),
            |id| self.tree.aggregate.started_workplace_of(id),
            session_id,
        )
    }
}

/// 1 本の実行木の事実を 1 件ずつ受け取って、実行木の状態と Session の状態を進める。
///
/// 全件からの導出と、追記された事実だけを足す読み取りが、同じ規則を通る。
/// 行の表示と GC の生存保護が、ここを通す。AgentSession の読み込みは、実行木の状態を要らないので、
/// `TreeSessionFacts` だけを使う。
/// 失敗は、記録から実行木の状態を導けないことである。`TreeFold` の失敗を、その文言を持つ
/// `WorkflowError::CorruptStoredState` にして返す。
#[derive(Debug, Clone)]
pub struct ExecutionTreeFold {
    tree: TreeFold,
    sessions: SessionStates,
}

impl ExecutionTreeFold {
    /// 全件を読んで、fold の状態とその時点の結果を作る。実行木が存在しなければ None を返す。
    ///
    /// 実行木の状態を導けない行列と、失敗を返す行列の扱いは `TreeFold::from_records_observed` と同じである。
    /// 読み込めない実行木では、Session の状態を導かない。行を持たないので、行が引く状態も要らない。
    /// 読み込める実行木では、実行木が事実を 1 件反映するたびに、その事実と実行木の接続を
    /// Session の状態に渡す（`TreeFold::from_records_observed`）。接続を事実から導き直すことは無い。
    pub fn from_records(
        tree_id: &str,
        records: &[NodeFactRecord],
    ) -> Result<Option<(Self, FoldedExecutionTree)>, WorkflowError> {
        let Some((tree, view, sessions)) =
            TreeFold::from_records_observed(tree_id, records, &SessionStates::push)
                .map_err(WorkflowError::CorruptStoredState)?
        else {
            return Ok(None);
        };
        let result = FoldedExecutionTree {
            tree: view,
            sessions: sessions.views(),
        };
        Ok(Some((Self { tree, sessions }, result)))
    }

    /// この事実を足しても全件からの導出と同じ結果にならない場合に true を返す。
    /// 判断は `TreeFold::requires_restart` が決める。
    pub fn requires_restart(&self, record: &NodeFactRecord) -> bool {
        self.tree.requires_restart(record)
    }

    /// 事実 `record` を反映する。
    ///
    /// 実行木に反映し、反映できたら、その事実と実行木の接続を Session の状態に渡す
    /// （`TreeFold::push_observed`）。実行木が失敗した事実は、Session の状態に反映しない。
    /// 全件からの導出と同じ関数を通る。
    pub fn push(&mut self, record: &NodeFactRecord) -> Result<(), WorkflowError> {
        self.tree
            .push_observed(record, &mut self.sessions, &SessionStates::push)
            .map_err(WorkflowError::CorruptStoredState)
    }

    /// 現時点の、実行木の状態と Session の状態。
    pub fn view(&self) -> Result<FoldedExecutionTree, WorkflowError> {
        Ok(FoldedExecutionTree {
            tree: self
                .tree
                .view()
                .map_err(WorkflowError::CorruptStoredState)?,
            sessions: self.sessions.views(),
        })
    }
}

#[cfg(test)]
#[path = "execution_fold_test.rs"]
mod execution_fold_tests;
