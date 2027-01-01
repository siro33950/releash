//! 実行木の事実から、AgentSession の状態を導く。
//!
//! AgentSession の lifecycle、活動、表示名、会話の関連付けを事実から導く規則は、ここだけが持つ。
//! lifecycle の遷移は `AgentSessionLifecycle`、活動の遷移は `SessionActivity` が決める。
//! AgentSession の操作と同じ遷移を使う。

use std::collections::HashMap;
use std::sync::Arc;

use crate::domain::agent_session::aggregates::AgentSessionLifecycle;
use crate::domain::agent_session::SessionActivity;
use crate::domain::workflow::value_objects::ConversationInheritance;
use crate::domain::workflow::{
    NodeDefinitionId, NodeExecutionId, NodeFact, NodeFactRecord, NodeKindName, ReplayedFact,
    SessionConnections, StartedSession, StartedWorkplace,
};

/// 事実から導いた、1 つの Session の状態。
/// AgentSession の読み込み、行の表示、GC の生存保護が、同じ規則で導いたこの値を読む。
/// 進めるのは [`SessionStates`] だけである。agent_session の domain の外からは、読むことしかできない。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionFactsView {
    provider_session_id: Option<String>,
    transcript_ref: Option<String>,
    manual_name: Option<String>,
    provider_session_title: Option<String>,
    initial_instruction_admitted: bool,
    /// 事実を記録した順に `AgentSessionLifecycle::after_fact` で進めた lifecycle。
    lifecycle: AgentSessionLifecycle,
    /// 活動と、会話を再開してからその活動を観測したか。`SessionActivity::after_fact` で進める。
    activity: SessionActivity,
    /// 最後の引き継ぎより後に受け付けた、続きの指示の受理の識別子。記録した順である。
    admitted_continuations: Vec<String>,
}

impl SessionFactsView {
    /// Session が、最後の引き継ぎより後に受け付けた、続きの指示の受理の識別子。
    /// AgentSession が、同じ識別子の再送を拒むために使う（`AgentSession::restore` が読む）。
    /// 実行木が続きの指示を渡すのは、Session をいま使っている NodeExecution に対してだけなので、
    /// 前の NodeExecution が使っていた間の受理は持たない。
    pub fn admitted_continuations(&self) -> &[String] {
        &self.admitted_continuations
    }

    /// 記録された provider の会話の ID。
    pub fn provider_session_id(&self) -> Option<&str> {
        self.provider_session_id.as_deref()
    }

    /// 記録された会話の transcript の場所。
    pub fn transcript_ref(&self) -> Option<&str> {
        self.transcript_ref.as_deref()
    }

    /// 利用者が付けた名前。
    pub fn manual_name(&self) -> Option<&str> {
        self.manual_name.as_deref()
    }

    /// provider が付けた会話の題。
    pub fn provider_session_title(&self) -> Option<&str> {
        self.provider_session_title.as_deref()
    }

    /// 初回の指示を受け付けたか。
    pub fn initial_instruction_admitted(&self) -> bool {
        self.initial_instruction_admitted
    }

    pub fn lifecycle(&self) -> AgentSessionLifecycle {
        self.lifecycle
    }

    pub fn activity(&self) -> SessionActivity {
        self.activity
    }

    pub fn is_open(&self) -> bool {
        self.lifecycle == AgentSessionLifecycle::Open
    }
}

/// 1 つの Session の事実を 1 件ずつ受け取って、Session の状態を進める。
#[derive(Debug, Clone, Default)]
struct SessionFactsFold {
    /// Session の状態。読み取りの結果（[`SessionStates::views`]）と共有する。事実を反映するときは、
    /// 結果と共有している間だけ、この Session の状態を複製してから変える。
    view: Arc<SessionFactsView>,
}

impl SessionFactsFold {
    /// Session `session_id` の事実 `record` を、Session の状態に反映する。
    /// Session の ID を持つ事実は、ID が `session_id` と同じものだけを渡す。
    ///
    /// lifecycle は `AgentSessionLifecycle::after_fact`、活動は `SessionActivity::after_fact` で進める。
    /// どの事実で何が変わるかは、その 2 つが決める。ここでは決め直さない。
    /// 接続（`SessionAttached`）は、provider の会話と初回の指示の受理を反映する。同じ事実が、会話の関連付けと、
    /// 初回の指示の受理の更新も記録するので、プロセスが起きたことを表さない。lifecycle は変えない。
    /// 引き継ぎ（`SessionInherited`）は、lifecycle も活動も変えない。接続先が変わっただけで、プロセスは
    /// 起きていないからである。続きの指示の受理の識別子だけを空にする。Session をいま使う NodeExecution が
    /// 変わったので、前の NodeExecution が使っていた間の受理は持たない。ここに届く引き継ぎは、
    /// NodeExecution を Session に接続したものだけである（[`TreeSessionFacts::push`]）。
    /// Session をいま使っている NodeExecution は、ここでは決めない。実行木だけが持つ
    /// （`ExecutionTree::session_current_node`）。
    /// タイトルの観測（`ProviderSessionTitleObserved`）は、その時点の lifecycle が受け付けるとき
    /// （`AgentSessionLifecycle::accepts_provider_session_title`）だけ反映する。lifecycle は、この事実より前の
    /// 事実で進めた値を使う。
    /// 表示名（`SessionNodeRenamed`）は、そのまま反映する。
    /// 続きの指示の受理（`SessionContinuationAdmitted`）は、識別子を記録した順に足す。
    fn push(&mut self, record: &NodeFactRecord) {
        use crate::domain::workflow::NodeFact;
        let view = Arc::make_mut(&mut self.view);
        match &record.fact {
            NodeFact::SessionAttached(fact) => {
                if fact.provider_session_id.is_some() {
                    view.provider_session_id
                        .clone_from(&fact.provider_session_id);
                    view.transcript_ref.clone_from(&fact.transcript_ref);
                }
                view.initial_instruction_admitted |= fact.initial_instruction_admitted;
            }
            NodeFact::SessionInherited(_) => view.admitted_continuations.clear(),
            NodeFact::SessionContinuationAdmitted(fact) => {
                view.admitted_continuations.push(fact.request_id.clone())
            }
            NodeFact::SessionNodeRenamed(fact) => view.manual_name = Some(fact.name.clone()),
            NodeFact::ProviderSessionTitleObserved(fact)
                if view.lifecycle.accepts_provider_session_title() =>
            {
                view.provider_session_title = Some(fact.title.clone())
            }
            _ => {}
        }
        view.activity = view.activity.after_fact(&record.fact);
        view.lifecycle = view.lifecycle.after_fact(&record.fact);
    }
}

/// 1 本の実行木が接続している Session の状態を、事実を 1 件ずつ受け取って進める。
///
/// Session の状態を事実から導く規則は、ここだけが持つ。AgentSession の読み込みも、行の表示も、
/// GC の生存保護も、ここが導いた状態を読む。
/// NodeExecution と Session の接続は持たない。接続は、事実を渡す側が `SessionConnections` で渡す。
/// 実行木を読み込まずに導くときは [`TreeSessionFacts`] が、実行木と同時に導くときは実行木が、接続を持つ。
/// 実行木と同時に導くときは、実行木の fold が、反映した事実と接続を [`Self::push`] に渡す。
/// 状態は Session ごとに 1 つだけ持つ。同じ Session を複数の NodeExecution が接続していても、複製しない。
/// 持つ量は、Session の数と、最後の引き継ぎより後に受け付けた続きの指示の数に比例する。事実の履歴は持たない。
#[derive(Debug, Clone, Default)]
pub struct SessionStates {
    sessions: HashMap<String, SessionFactsFold>,
}

impl SessionStates {
    /// 接続に反映し終えた事実 `replayed` を、Session の状態に反映する。
    ///
    /// `replayed` は、事実と、その事実を反映した後の接続と、その事実が NodeExecution を Session に
    /// 接続したかを結び付けた値である。接続に事実を反映した操作だけが作るので、ここに食い違った
    /// 組み合わせは届かない。以下、`replayed` の事実を `record` と書く。
    /// 事実は、`record` の NodeExecution が接続している Session の状態に反映する。同じ Session を接続した
    /// NodeExecution の事実は、どの NodeExecution に記録されていても、その Session の状態に反映する。
    /// 次の事実は、どの Session にも反映しない。
    ///
    /// - Session を接続していない NodeExecution の事実。
    /// - Session の ID を持つ事実（`SessionAttached`、`SessionInherited`、`SessionContinuationAdmitted`）の
    ///   うち、ID が NodeExecution の接続している Session と違うもの。
    /// - 接続済みの NodeExecution の `SessionInherited`。引き継ぎは、NodeExecution を Session に接続した
    ///   ときだけ反映する。
    ///
    /// root（`record.meta.parent_id` が None）の `ArchiveRequested` と `RestoreRequested` は、
    /// その時点で接続されているすべての Session に 1 回ずつ反映する。
    /// 後から現れた Session は `Open` で始める。それより前のアーカイブと復元は反映しない。その Session の
    /// プロセスを止めたものではないからである。実行木がアーカイブされているかは、実行木だけが持つ。
    /// アーカイブされている実行木は Session を接続しない（`ExecutionTree::can_start_node_process`）ので、
    /// アーカイブされている間に現れる Session は無い。
    /// 開始の事実（`Started`）は読まない。
    pub fn push(&mut self, replayed: ReplayedFact<'_>) {
        use crate::domain::workflow::NodeFact;
        let record = replayed.record();
        if record.meta.parent_id.is_none()
            && matches!(
                record.fact,
                NodeFact::ArchiveRequested(_) | NodeFact::RestoreRequested
            )
        {
            for session in self.sessions.values_mut() {
                session.push(record);
            }
            return;
        }
        let Some(id) = replayed
            .connections()
            .session_of(&record.meta.node_execution_id)
        else {
            return;
        };
        let reflected = match &record.fact {
            NodeFact::SessionAttached(fact) => fact.session_id == id,
            NodeFact::SessionInherited(_) => replayed.connected(),
            NodeFact::SessionContinuationAdmitted(fact) => fact.session_id == id,
            _ => true,
        };
        if reflected {
            self.sessions.entry(id.to_owned()).or_default().push(record);
        }
    }

    /// Session の ID ごとの、現時点の状態。
    ///
    /// 状態は複製せず、ここが持つ値を共有して返す。返した後に事実を反映しても、返した値は変わらない。
    /// 事実を反映した Session の状態だけが、反映するときに複製される。ほかの Session の状態は、
    /// 何度読んでも同じ値を共有する。
    pub fn views(&self) -> HashMap<String, Arc<SessionFactsView>> {
        self.sessions
            .iter()
            .map(|(id, fold)| (id.clone(), Arc::clone(&fold.view)))
            .collect()
    }
}

/// 実行木を読み込まずに、その実行木が接続している Session の状態を事実から導く。
///
/// 実行木の状態も、実行定義も読まない。実行木を読み込めないときも、その実行木が接続している
/// Session を読み込めて、開いて、再開できるようにするためである。AgentSession の読み込みが使う。
/// 接続は、接続の事実を `SessionConnections::replay_connection` で反映して持つ。実行木の再生が通す関数と
/// 同じである。接続の事実が成り立つかも、その関数が確かめる。照らす値は、開始の事実から、ここが控える。
/// Session の状態は [`SessionStates`] が導く。接続の規則も、作業場所を決める規則も、状態の規則も、
/// ここでは持たない。
/// 導くのは、1 本の実行木（[`Self::new`] に渡した `tree_id`）の事実だけからである。
#[derive(Debug, Clone)]
pub struct TreeSessionFacts {
    tree_id: String,
    states: SessionStates,
    connections: SessionConnections,
    /// 開始の事実が記録した値。Session でない NodeExecution のものも控える。作業場所は、親をたどって決まる。
    started: HashMap<NodeExecutionId, StartedNode>,
}

/// 開始の事実が記録した値のうち、接続の事実と照らすのに使うもの。
#[derive(Debug, Clone)]
struct StartedNode {
    kind: NodeKindName,
    definition_id: NodeDefinitionId,
    parent_id: Option<NodeExecutionId>,
    inheritance: ConversationInheritance,
}

impl TreeSessionFacts {
    /// 実行木 `tree_id` の、まだ事実を 1 件も反映していない状態を作る。
    pub fn new(tree_id: &str) -> Self {
        Self {
            tree_id: tree_id.to_owned(),
            states: SessionStates::default(),
            connections: SessionConnections::default(),
            started: HashMap::new(),
        }
    }

    /// 事実 `record` の接続を反映してから、Session の状態に反映する（[`SessionStates::push`]）。
    ///
    /// 渡す事実は、実行木の事実の一部でもよい。ある Session の状態は、その Session を接続した
    /// NodeExecution の事実と、root の `ArchiveRequested` と `RestoreRequested` だけで決まる。
    /// 接続の事実を渡すときは、その NodeExecution の開始の事実を、先に渡す。引き継ぎの事実
    /// （`SessionInherited`）を渡すときは、相手の NodeExecution の開始の事実も、先に渡す。
    /// 相手の定義の ID は、相手の開始の事実から決まる。引けなければ、引き継ぎを受け付けない。
    /// 相手の作業場所は見ない。Session の作業場所は、Session をいま使っている NodeExecution から root までの
    /// 開始の事実から決まる。
    /// 接続として成り立たない事実（`SessionConnections::replay_connection` が拒むもの）は、接続にも
    /// Session の状態にも反映せず、`MalformedConnection` で失敗する。実行木の再生が、同じ事実で実行木を
    /// 読み込めないものにするのと同じ規則である。
    /// 別の実行木の事実（`record.meta.tree_id` が、この実行木の ID と違う）は、接続にも Session の状態にも
    /// 反映せず、`FactOfAnotherTree` で失敗する。実行木の fold（`TreeFold::push_observed`）と同じ扱いである。
    pub fn push(
        &mut self,
        record: &NodeFactRecord,
    ) -> Result<(), super::AgentSessionDerivationError> {
        if record.meta.tree_id != self.tree_id {
            return Err(super::AgentSessionDerivationError::FactOfAnotherTree);
        }
        if let NodeFact::Started(fact) = &record.fact {
            self.started.insert(
                record.meta.node_execution_id.clone(),
                StartedNode {
                    kind: record.meta.kind,
                    definition_id: fact.definition_id.clone(),
                    parent_id: record.meta.parent_id.clone(),
                    inheritance: fact.inheritance.clone(),
                },
            );
        }
        let started = &self.started;
        let replayed = self
            .connections
            .replay_connection(record, |id| Self::started_session(started, id))
            .map_err(super::AgentSessionDerivationError::MalformedConnection)?;
        self.states.push(replayed);
        Ok(())
    }

    /// 控えた開始の事実 `started` から、Session の NodeExecution `id` の、開始の事実が記録した値を引く。
    ///
    /// 開始の事実を控えていない NodeExecution と、Session でない NodeExecution には None を返す。
    fn started_session<'a>(
        started: &'a HashMap<NodeExecutionId, StartedNode>,
        id: &NodeExecutionId,
    ) -> Option<StartedSession<'a>> {
        let node = started
            .get(id)
            .filter(|node| node.kind == NodeKindName::Session)?;
        Some(StartedSession {
            definition_id: &node.definition_id,
            inheritance_source: node.inheritance.source(),
        })
    }

    /// 控えた開始の事実 `started` から、NodeExecution `id` の作業場所を決める。
    ///
    /// NodeExecution 自身から root へ向かう順に親を引いて、`StartedWorkplace::of_chain` に渡す。
    /// 開始の事実を控えていない NodeExecution に行き着いたら、そこで値を引けない。親をたどる回数は、
    /// 控えた開始の事実の数までである。それを超えたら、親の参照が輪になった壊れた記録なので、値を引けない。
    fn workplace<'a>(
        started: &'a HashMap<NodeExecutionId, StartedNode>,
        id: &NodeExecutionId,
    ) -> StartedWorkplace<'a> {
        let mut next = Some(id);
        let mut remaining = started.len();
        StartedWorkplace::of_chain(std::iter::from_fn(|| {
            let node = started
                .get(next.take()?)
                .filter(|_| remaining > 0)
                .ok_or(());
            remaining = remaining.saturating_sub(1);
            next = node.ok().and_then(|node| node.parent_id.as_ref());
            Some(node.map(|node| &node.inheritance))
        }))
    }

    /// ここまでに渡された接続の事実が記録した、NodeExecution と Session の接続。
    /// AgentSession をいま使っている NodeExecution は、ここから引く（`SessionConnections::current_node`）。
    pub fn connections(&self) -> &SessionConnections {
        &self.connections
    }

    /// Session の ID ごとの、現時点の状態（[`SessionStates::views`]）。
    pub fn views(&self) -> HashMap<String, Arc<SessionFactsView>> {
        self.states.views()
    }

    /// Session `session_id` の AgentSession の項目を決める（`session_fields_from_facts`）。
    ///
    /// Session の状態も、Session をいま使っている NodeExecution も、その定義と作業場所も、ここが同じ事実から
    /// 導いた値を渡す。呼び出し元は、別の Session の状態や、別の接続や、別の NodeExecution の作業場所を
    /// 組み合わせられない。
    /// 作業場所を決めるので、Session をいま使っている NodeExecution から root までの開始の事実を、先に
    /// [`Self::push`] に渡しておく。渡していなければ、作業場所を決められずに失敗する。
    /// 項目を決めてよいかと、失敗は `session_fields_from_facts` が決める。
    pub(crate) fn session_fields(
        &self,
        session_id: &str,
        context: &super::SessionExecutionContext,
    ) -> Result<super::DerivedAgentSessionFields, super::AgentSessionDerivationError> {
        super::session_derivation::session_fields_from_facts(
            &self.tree_id,
            self.states
                .sessions
                .get(session_id)
                .map(|fold| fold.view.as_ref()),
            context,
            &self.connections,
            |id| Self::started_session(&self.started, id),
            |id| Self::workplace(&self.started, id),
            session_id,
        )
    }
}

#[cfg(test)]
#[path = "session_facts_test.rs"]
mod session_facts_tests;
