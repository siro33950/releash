use super::session_facts::SessionFactsView;
use crate::domain::agent_session::aggregates::{
    AgentSessionLifecycle, AgentSessionTreeLocation, AgentSessionTreeLocationError,
};
use crate::domain::provider_lifecycle::ProviderKind;

/// 実行木の root の記録と、Session の定義から読んだ値。
///
/// どの実行木の、どの定義について読んだ値かを一緒に持つ（`tree_id`、`definition_id`）。
/// AgentSession の項目を決めるとき（`session_fields_from_facts`）に、Session をいま使っている NodeExecution が、
/// その実行木で、その定義を実行していることを、開始の事実に照らして確かめる。別の実行木や、別の定義について
/// 読んだ値は、AgentSession に組み込めない。
/// NodeExecution ごとに決まる値（作業場所）は、ここに持たない。開始の事実から domain が導く。
/// 同じ Session を接続する NodeExecution は、同じ定義の呼び出しである。そのどれについて読んでも、
/// provider、model と権限は同じである。
/// 項目は、[`Self::new`] で 1 度に渡して作る。作った後は、どの項目も書き換えられない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionExecutionContext {
    /// この値を読んだ実行木。
    tree_id: String,
    /// `provider` と `launch_options` を読んだ、Session の定義。
    definition_id: crate::domain::workflow::NodeDefinitionId,
    workspace_identity: String,
    workspace_worktree_path: String,
    launched_as: crate::domain::workflow::ExecutionTreeLaunch,
    provider: ProviderKind,
    /// provider を起動するときの model と権限。`provider` と同じく、Session の定義から導く。
    /// 単独の AgentSession では、どちらも持たない。
    launch_options: crate::domain::agent_session::ProviderLaunchOptions,
}

impl SessionExecutionContext {
    /// 実行木 `tree_id` の root の記録と、定義 `definition_id` について読んだ値で作る。
    ///
    /// `workspace_identity`、`workspace_worktree_path`、`launched_as` は、実行木の root の記録の値である。
    /// `provider` と `launch_options` は、定義 `definition_id` の値を渡す。
    pub(crate) fn new(
        tree_id: String,
        definition_id: crate::domain::workflow::NodeDefinitionId,
        workspace_identity: String,
        workspace_worktree_path: String,
        launched_as: crate::domain::workflow::ExecutionTreeLaunch,
        provider: ProviderKind,
        launch_options: crate::domain::agent_session::ProviderLaunchOptions,
    ) -> Self {
        Self {
            tree_id,
            definition_id,
            workspace_identity,
            workspace_worktree_path,
            launched_as,
            provider,
            launch_options,
        }
    }

    /// 実行木の worktree の path。
    pub(crate) fn workspace_worktree_path(&self) -> &str {
        &self.workspace_worktree_path
    }
}

#[cfg(test)]
#[path = "session_derivation_test.rs"]
mod session_derivation_tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgentSessionDerivationError {
    SessionTreeRootIdentityMismatch,
    InvalidTreeLocation,
    /// 別の実行木の事実を渡された。
    FactOfAnotherTree,
    /// 接続の事実が、開始の事実が記録した値に照らして、接続として成り立たない。中身はその理由。
    MalformedConnection(crate::domain::workflow::SessionConnectionError),
}

/// 事実から導いた、1 つの AgentSession を復元する値。
///
/// Session の ID と、その Session の状態、接続先、lifecycle を、同じ事実から導いて 1 つの値に閉じる。
/// 作れるのは `session_fields_from_facts` だけで、項目は agent_session の domain の外から書き換えられない。
/// AgentSession は、この値から復元する（`AgentSession::restore`）。別の Session の ID や状態を
/// 組み合わせて復元することはできない。ほかの層は、項目を読むことだけができる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DerivedAgentSessionFields {
    pub(in crate::domain::agent_session) session_id: String,
    pub(in crate::domain::agent_session) tree_location: AgentSessionTreeLocation,
    pub(in crate::domain::agent_session) provider: ProviderKind,
    pub(in crate::domain::agent_session) launch_options:
        crate::domain::agent_session::ProviderLaunchOptions,
    pub(in crate::domain::agent_session) workspace_identity: String,
    pub(in crate::domain::agent_session) worktree_path: String,
    pub(in crate::domain::agent_session) session_facts: SessionFactsView,
}

impl DerivedAgentSessionFields {
    pub(crate) fn tree_location(&self) -> &AgentSessionTreeLocation {
        &self.tree_location
    }

    pub(crate) fn provider(&self) -> ProviderKind {
        self.provider
    }

    pub(crate) fn workspace_identity(&self) -> &str {
        &self.workspace_identity
    }

    pub(crate) fn worktree_path(&self) -> &str {
        &self.worktree_path
    }

    /// Session の lifecycle。Session の状態（[`Self::session_facts`]）が持つ値である。
    pub(crate) fn lifecycle(&self) -> AgentSessionLifecycle {
        self.session_facts.lifecycle()
    }

    pub(crate) fn session_facts(&self) -> &SessionFactsView {
        &self.session_facts
    }
}

/// 導出済みの session 状態から AgentSession の項目を決める。
///
/// `tree_id` は、状態と接続を導いた実行木の ID、`session_facts` は、Session `session_id` の状態、
/// `connections` は、同じ事実から導いた接続である。`started` は、同じ事実のうち開始の事実が記録した値を、
/// Session の NodeExecution の ID から引く関数である。`workplace` は、同じ事実から、NodeExecution の作業場所を
/// ID から決める関数である。
/// AgentSession をいま使っている NodeExecution は、`connections` から引く（`SessionConnections::current_node`）。
/// AgentSession の作業場所は、その NodeExecution の作業場所である。`workplace` は、その NodeExecution に
/// ついて 1 度だけ呼ぶ。項目を決められないと分かった後は呼ばない。
/// 実行木の worktree（`StartedWorkplace::Root`）なら `context` の実行木の worktree の path、専用の worktree
/// なら、その path になる。Session を引き継いだ NodeExecution は、相手の作業場所ではなく、自分の作業場所で
/// 動く。そのため、Session をいま使っている NodeExecution が変わると、AgentSession の作業場所は、その
/// NodeExecution の作業場所に変わる。同じ会話でプロセスを起こすときも、この作業場所で起こす。
/// 次のときは `InvalidTreeLocation` で失敗する。
/// - `context` が、別の実行木について読んだ値である（`SessionExecutionContext::tree_id` が `tree_id` と違う）。
/// - Session の状態が無い（`session_facts` が None）。
/// - Session を接続した NodeExecution が無い。または、その開始の事実の値を `started` から引けない。
/// - `context` が、Session をいま使っている NodeExecution の定義（`StartedSession::definition_id`）とは別の
///   定義について読んだ値である。
/// - Session をいま使っている NodeExecution の作業場所を決められない（`StartedWorkplace::Unknown`）。
///
/// 項目を決めてよいかは、ここだけが確かめる。
/// 呼べるのは domain だけである。状態と接続と開始の事実を持つもの（`TreeSessionFacts::session_fields`、
/// `FoldedExecutionTree::session_fields`）が、自分の値を渡す。ほかの層は、その 2 つを入口にするので、
/// 別の Session の状態や、別の接続や、別の NodeExecution の作業場所を組み合わせられない。
pub(in crate::domain) fn session_fields_from_facts<'s>(
    tree_id: &str,
    session_facts: Option<&SessionFactsView>,
    context: &SessionExecutionContext,
    connections: &crate::domain::workflow::SessionConnections,
    started: impl Fn(
        &crate::domain::workflow::NodeExecutionId,
    ) -> Option<crate::domain::workflow::StartedSession<'s>>,
    workplace: impl FnOnce(
        &crate::domain::workflow::NodeExecutionId,
    ) -> crate::domain::workflow::StartedWorkplace<'s>,
    session_id: &str,
) -> Result<DerivedAgentSessionFields, AgentSessionDerivationError> {
    use crate::domain::workflow::StartedWorkplace;
    let invalid = AgentSessionDerivationError::InvalidTreeLocation;
    let session_facts = session_facts.ok_or(invalid.clone())?.clone();
    let node_execution_id = connections
        .current_node(session_id)
        .ok_or(invalid.clone())?;
    let started = started(node_execution_id).ok_or(invalid.clone())?;
    if context.tree_id != tree_id || started.definition_id != &context.definition_id {
        return Err(invalid);
    }
    let worktree_path = match workplace(node_execution_id) {
        StartedWorkplace::Root => context.workspace_worktree_path.clone(),
        StartedWorkplace::Isolated(worktree) => worktree.path.clone(),
        StartedWorkplace::Unknown => return Err(invalid),
    };
    let tree_location = AgentSessionTreeLocation::for_agent_session(
        &context.tree_id,
        node_execution_id.as_str(),
        context.launched_as,
        session_id,
    )
    .map_err(|error| match error {
        AgentSessionTreeLocationError::SessionTreeRootIdentityMismatch => {
            AgentSessionDerivationError::SessionTreeRootIdentityMismatch
        }
        AgentSessionTreeLocationError::EmptyTreeId
        | AgentSessionTreeLocationError::EmptyNodeExecutionId => {
            AgentSessionDerivationError::InvalidTreeLocation
        }
    })?;

    Ok(DerivedAgentSessionFields {
        session_id: session_id.to_owned(),
        tree_location,
        provider: context.provider,
        launch_options: context.launch_options.clone(),
        workspace_identity: context.workspace_identity.clone(),
        worktree_path,
        session_facts,
    })
}
