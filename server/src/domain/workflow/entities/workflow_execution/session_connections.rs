//! 実行木の、NodeExecution と Session の接続。

use std::collections::HashMap;

use crate::domain::workflow::value_objects::{ConversationInheritance, IsolatedWorktree};
use crate::domain::workflow::{NodeDefinitionId, NodeExecutionId, NodeFact, NodeFactRecord};

/// 開始の事実が記録した、Session の NodeExecution の値のうち、接続の事実と照らすもの。
///
/// 接続の事実を再生する側が、開始済みの Session の NodeExecution について渡す
/// （[`SessionConnections::replay_connection`]）。どれも、開始の事実が記録した後に変わらない。
#[derive(Debug, Clone, Copy)]
pub struct StartedSession<'a> {
    /// NodeExecution が実行する定義の ID。
    pub definition_id: &'a NodeDefinitionId,
    /// 開始の事実が記録した、引き継ぐ相手（`ConversationInheritance::source`）。
    pub inheritance_source: Option<&'a NodeExecutionId>,
    /// NodeExecution の作業場所。
    pub workplace: StartedWorkplace<'a>,
}

/// 開始の事実から決めた、NodeExecution の作業場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartedWorkplace<'a> {
    /// 実行木の worktree。
    Root,
    /// 専用の worktree。NodeExecution が作ったものか、祖先のものか、引き継いだものである。
    Isolated(&'a IsolatedWorktree),
    /// 祖先の開始の事実が再生の範囲に無くて、決められない。
    Unknown,
}

impl<'a> StartedWorkplace<'a> {
    /// NodeExecution 自身から root へ向かう順の、会話と worktree の始まり方 `chain` から、作業場所を決める。
    ///
    /// どこで止めてどの worktree を採るかは `ConversationInheritance::try_effective_worktree` が決める。
    /// 作業場所が決まる前に、祖先の値を引けなかったら（`Err`）、`Unknown` を返す。
    pub fn of_chain<E>(
        chain: impl IntoIterator<Item = Result<&'a ConversationInheritance, E>>,
    ) -> Self {
        match ConversationInheritance::try_effective_worktree(chain) {
            Ok(Some(worktree)) => Self::Isolated(worktree),
            Ok(None) => Self::Root,
            Err(_) => Self::Unknown,
        }
    }
}

/// 接続の事実が、開始の事実が記録した値に照らして、接続として成り立たない理由。
///
/// 成り立たない事実は、壊れた記録である。実行木の操作は、成り立たない接続を記録しない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionConnectionError {
    /// 接続の事実が付く NodeExecution が、開始済みの Session の NodeExecution でない。
    NotStartedSession { node_execution_id: NodeExecutionId },
    /// 引き継ぐ相手が、NodeExecution の開始の事実が記録した相手でない。
    SourceNotRecorded {
        node_execution_id: NodeExecutionId,
        source: NodeExecutionId,
    },
    /// 引き継ぐ相手が、別の定義を実行している。
    AnotherDefinition {
        node_execution_id: NodeExecutionId,
        source: NodeExecutionId,
    },
    /// 引き継ぐ相手と同じ作業場所で動くと確かめられない。
    AnotherWorkplace {
        node_execution_id: NodeExecutionId,
        source: NodeExecutionId,
    },
}

impl std::fmt::Display for SessionConnectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotStartedSession { node_execution_id } => write!(
                f,
                "session connection names '{node_execution_id}', which is not a started Session NodeExecution"
            ),
            Self::SourceNotRecorded {
                node_execution_id,
                source,
            } => write!(
                f,
                "NodeExecution '{node_execution_id}' inherits a Session from '{source}', which its started fact does not name"
            ),
            Self::AnotherDefinition {
                node_execution_id,
                source,
            } => write!(
                f,
                "NodeExecution '{node_execution_id}' inherits a Session from '{source}', which runs another definition"
            ),
            Self::AnotherWorkplace {
                node_execution_id,
                source,
            } => write!(
                f,
                "NodeExecution '{node_execution_id}' inherits a Session from '{source}', which does not run in the same workplace"
            ),
        }
    }
}

/// NodeExecution と、その NodeExecution が接続した Session の関わり。
///
/// Session の会話を持つのは、その Session をいま使っている NodeExecution（`Current`）だけである。
/// Session ごとに 1 つである。Node の表の行は、この値で、Terminal、Session が出す表示状態、利用者が
/// Session に付けた名前を持つかを決める。
/// 決めるのは [`SessionConnections::use_of`] だけである。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NodeSessionUse {
    /// Session を接続していない。
    #[default]
    NotConnected,
    /// 接続した Session を、いま使っている。値は、その Session の ID である。
    Current(String),
    /// 接続した Session を、別の NodeExecution が引き継いだ。
    HandedOver,
}

impl NodeSessionUse {
    /// いま使っている Session の ID を返す。`Current` でなければ None を返す。
    pub fn current(&self) -> Option<&str> {
        match self {
            Self::Current(id) => Some(id),
            Self::NotConnected | Self::HandedOver => None,
        }
    }

    /// 接続した Session を、別の NodeExecution が引き継いだか。`HandedOver` のときだけ真を返す。
    ///
    /// 真のとき、[`Self::current`] は None を返す。API に出す「引き継がれたか」は、この値である。
    pub fn handed_over(&self) -> bool {
        matches!(self, Self::HandedOver)
    }
}

/// 1 本の実行木の中で、どの NodeExecution がどの Session を接続しているかと、Session をいま使っている
/// NodeExecution。実行木（`ExecutionTree`）の状態の一部である。
///
/// 接続の状態と、接続を受け付ける規則を持つ型は、これだけである。実行木が持つ。
/// 接続を変えられるのは、実行木の操作と、事実の再生（[`Self::replay_connection`]）だけである。
/// 実行木を読み込まずに Session の状態を導くとき（`TreeSessionFacts`）も、同じ型を、接続の事実から進める。
/// AgentSession が持つ NodeExecution は、この型が返す値（[`Self::current_node`]）である。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionConnections {
    sessions: HashMap<NodeExecutionId, String>,
    current_nodes: HashMap<String, NodeExecutionId>,
}

impl SessionConnections {
    /// NodeExecution `node_execution_id` が接続している Session の ID を返す。接続していなければ None を返す。
    pub fn session_of(&self, node_execution_id: &NodeExecutionId) -> Option<&str> {
        self.sessions.get(node_execution_id).map(String::as_str)
    }

    /// Session `session_id` をいま使っている NodeExecution の ID を返す。
    ///
    /// その Session を最後に接続した NodeExecution である。その Session を接続した NodeExecution が
    /// 無ければ None を返す。
    pub fn current_node(&self, session_id: &str) -> Option<&NodeExecutionId> {
        self.current_nodes.get(session_id)
    }

    /// NodeExecution `node_execution_id` と、その NodeExecution が接続した Session の関わりを返す。
    ///
    /// Session を接続していなければ `NotConnected` を返す。接続した Session をいま使っている
    /// NodeExecution（[`Self::current_node`]）が、この NodeExecution なら `Current` を、別の NodeExecution なら
    /// `HandedOver` を返す。
    /// 引き継ぎ（[`Self::inherit`]）を受け付けると、相手は `HandedOver` に、引き継いだ NodeExecution は
    /// `Current` になる。新しい Session を最初に接続（[`Self::attach`]）しても、別の Session を使っている
    /// NodeExecution の値は変わらない。
    pub fn use_of(&self, node_execution_id: &NodeExecutionId) -> NodeSessionUse {
        match self.session_of(node_execution_id) {
            None => NodeSessionUse::NotConnected,
            Some(id) if self.current_node(id) == Some(node_execution_id) => {
                NodeSessionUse::Current(id.to_owned())
            }
            Some(_) => NodeSessionUse::HandedOver,
        }
    }

    /// Session `session_id` を、NodeExecution `node_execution_id` に最初に接続する。接続したら true を返す。
    ///
    /// 受け付けるのは、NodeExecution がまだ Session を接続しておらず、その Session をどの NodeExecution も
    /// 使っていないときだけである。NodeExecution が接続する Session は 1 つだけで、使われている Session を
    /// 別の NodeExecution に接続できるのは、引き継ぎ（[`Self::inherit`]）だけである。
    /// 受け付けないときは、何も変えずに false を返す。
    /// 接続したら、その NodeExecution を、Session をいま使っている NodeExecution にする。
    pub(super) fn attach(&mut self, node_execution_id: &NodeExecutionId, session_id: &str) -> bool {
        if self.sessions.contains_key(node_execution_id)
            || self.current_nodes.contains_key(session_id)
        {
            return false;
        }
        self.connect(node_execution_id, session_id);
        true
    }

    /// NodeExecution `node_execution_id` が、NodeExecution `source` から Session `session_id` を引き継ぐ。
    /// 引き継いだら `Ok(true)` を返す。
    ///
    /// 引き継ぎを記録する操作（`ExecutionTree::attach_inherited_session`）も、引き継ぎの事実の再生
    /// （[`Self::replay_connection`]）も、ここを通す。引き継ぎを受け付ける規則のうち、開始の事実が記録した
    /// 値と接続だけで決まるものは、ここだけが持つ。
    /// `started` は、開始済みの Session の NodeExecution の値を、ID から引く関数である。
    /// 次のときは、引き継ぎとして成り立たないので、何も変えずに理由を返して失敗する。
    ///
    /// - NodeExecution が、開始済みの Session の NodeExecution でない。
    /// - `source` が、NodeExecution の開始の事実が記録した相手でない。会話を引き継がずに始まった
    ///   NodeExecution は、引き継がない。
    /// - `source` の定義の ID が、NodeExecution と違う。
    /// - `source` の作業場所が、NodeExecution の作業場所と違う。どちらかの作業場所を決められないとき
    ///   （`StartedWorkplace::Unknown`）も、同じ作業場所だと確かめられないので、成り立たない。
    ///   1 つの Session を接続する NodeExecution は、どれも同じ作業場所で動く。
    ///
    /// 成り立つ引き継ぎを受け付けるのは、NodeExecution がまだ Session を接続しておらず、その Session をいま
    /// 使っている NodeExecution が `source` のときだけである。いま使っていない NodeExecution からは引き継げない。
    /// `source` を開始済みの Session の NodeExecution として引けないときも、受け付けない。Session を接続できる
    /// のは開始済みの Session の NodeExecution だけなので、引けない `source` は、その Session をいま使って
    /// いない。葉の Artifact を導く再生（`fold_leaf_artifact`）は、その葉の事実だけを再生するので、これに当たる。
    /// 定義の ID と作業場所を確かめずに引き継ぐ経路は無い。
    /// 受け付けないときは、何も変えずに `Ok(false)` を返す。
    /// 引き継いだら、その NodeExecution を、Session をいま使っている NodeExecution にする。
    /// 前の NodeExecution は、引き継がれた後も、その Session を接続したままである。
    pub(super) fn inherit<'s>(
        &mut self,
        node_execution_id: &NodeExecutionId,
        session_id: &str,
        source: &NodeExecutionId,
        started: impl Fn(&NodeExecutionId) -> Option<StartedSession<'s>>,
    ) -> Result<bool, SessionConnectionError> {
        let node = Self::started_session(node_execution_id, &started)?;
        let ids = || (node_execution_id.clone(), source.clone());
        if node.inheritance_source != Some(source) {
            let (node_execution_id, source) = ids();
            return Err(SessionConnectionError::SourceNotRecorded {
                node_execution_id,
                source,
            });
        }
        let Some(source_node) = started(source) else {
            return Ok(false);
        };
        if source_node.definition_id != node.definition_id {
            let (node_execution_id, source) = ids();
            return Err(SessionConnectionError::AnotherDefinition {
                node_execution_id,
                source,
            });
        }
        if node.workplace == StartedWorkplace::Unknown || node.workplace != source_node.workplace {
            let (node_execution_id, source) = ids();
            return Err(SessionConnectionError::AnotherWorkplace {
                node_execution_id,
                source,
            });
        }
        if self.sessions.contains_key(node_execution_id)
            || self.current_nodes.get(session_id) != Some(source)
        {
            return Ok(false);
        }
        self.connect(node_execution_id, session_id);
        Ok(true)
    }

    /// 接続の事実が付く NodeExecution `node_execution_id` を、開始済みの Session の NodeExecution として引く。
    /// 引けなければ、理由を返す。
    fn started_session<'s>(
        node_execution_id: &NodeExecutionId,
        started: &impl Fn(&NodeExecutionId) -> Option<StartedSession<'s>>,
    ) -> Result<StartedSession<'s>, SessionConnectionError> {
        started(node_execution_id).ok_or_else(|| SessionConnectionError::NotStartedSession {
            node_execution_id: node_execution_id.clone(),
        })
    }

    fn connect(&mut self, node_execution_id: &NodeExecutionId, session_id: &str) {
        self.sessions
            .insert(node_execution_id.clone(), session_id.to_owned());
        self.current_nodes
            .insert(session_id.to_owned(), node_execution_id.clone());
    }

    /// 事実 `record` が記録した接続を反映し、反映した結果（[`ReplayedFact`]）を返す。
    ///
    /// `started` は、開始済みの Session の NodeExecution の値を、ID から引く関数である。再生の範囲に無い
    /// NodeExecution と、Session でない NodeExecution には None を返す。
    /// `SessionAttached` は、開始済みの Session の NodeExecution に付いていることを確かめてから
    /// [`Self::attach`] に通す。`SessionInherited` は [`Self::inherit`] に通す。引き継ぎとして成り立つかは、
    /// その関数が確かめる。成り立たない事実は、壊れた記録なので、理由を返して失敗する。
    /// 受け付けなかった事実と、接続の事実でないものは、何も変えない。
    /// 事実から接続を導くときは、どこでもこの関数を通す。実行木の再生
    /// （`ExecutionTree::replay_session_connection`）も、実行木を読み込まずに Session の状態を導くとき
    /// （`TreeSessionFacts`）も通すので、同じ事実からは、同じ接続になり、同じ事実で失敗する。
    /// NodeExecution の状態は、事実を記録するときに実行木の操作（`ExecutionTree::attach_node_session`、
    /// `ExecutionTree::attach_inherited_session`）が決める。事実はその結果の記録なので、再生では確かめない。
    /// 実行木が持つ接続は、実行木の外から変えられない。実行木の外では、自分で持つ値だけを進められる。
    pub fn replay_connection<'a, 's>(
        &'a mut self,
        record: &'a NodeFactRecord,
        started: impl Fn(&NodeExecutionId) -> Option<StartedSession<'s>>,
    ) -> Result<ReplayedFact<'a>, SessionConnectionError> {
        let id = &record.meta.node_execution_id;
        let connected = match &record.fact {
            NodeFact::SessionAttached(fact) => {
                Self::started_session(id, &started)?;
                self.attach(id, &fact.session_id)
            }
            NodeFact::SessionInherited(fact) => {
                self.inherit(id, &fact.session_id, &fact.source, started)?
            }
            _ => false,
        };
        Ok(ReplayedFact {
            record,
            connections: self,
            connected,
        })
    }
}

/// 再生で反映し終えた事実 1 件と、反映した後の接続。
///
/// 事実と、反映した後の接続と、その事実が NodeExecution を Session に接続したかを、1 つの値に結び付ける。
/// 作るのは、事実を接続に適用した操作（[`SessionConnections::replay_connection`]）だけである。事実と、
/// 適用した接続と、適用の成否を、その操作が 1 つの値にして返す。実行木の fold（`TreeFold::push_observed`）は、
/// 実行木がその操作から受け取った値（`ExecutionTree::replay_session_connection`）を、そのまま渡す。
/// 受け取る側（`SessionStates::push`）に、食い違った組み合わせを渡せない。
#[derive(Debug, Clone, Copy)]
pub struct ReplayedFact<'a> {
    record: &'a NodeFactRecord,
    connections: &'a SessionConnections,
    connected: bool,
}

impl<'a> ReplayedFact<'a> {
    /// 反映した事実。
    pub fn record(&self) -> &'a NodeFactRecord {
        self.record
    }

    /// 事実を反映した後の接続。
    pub fn connections(&self) -> &'a SessionConnections {
        self.connections
    }

    /// この事実が、その NodeExecution を Session に接続したか。
    pub fn connected(&self) -> bool {
        self.connected
    }
}

#[cfg(test)]
#[path = "session_connections_test.rs"]
mod session_connections_tests;
