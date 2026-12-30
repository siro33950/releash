//! 統一 Node の純粋事実語彙。
//!
//! 外部入力・人間の行動・実行した副作用と、実行木の終端を記録する。
//! 終端事実は保存定義や現在の完了規則より優先される。
//!

use crate::domain::provider_lifecycle::ProviderKind;

use super::{
    ExecutionParentRef, ItemDefinitionRecord, NodeDefinitionId, NodeExecutionFailureKind,
    NodeExecutionId, NodeKindName, ResolvedWorkflowDefinition, TokenUsage,
};

#[cfg(test)]
#[path = "node_fact_test.rs"]
mod node_fact_tests;

/// 事実が、どの実行木の、どの NodeExecution の、何回目の attempt のものかを表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeFactMeta {
    pub tree_id: String,
    pub node_execution_id: NodeExecutionId,
    /// 親（合成子インスタンス）の node_execution_id。root は None。
    pub parent_id: Option<NodeExecutionId>,
    pub node_name: String,
    pub kind: NodeKindName,
    pub attempt: u32,
}

/// 記録された事実 1 件。実行木の中で記録された順 `seq` を持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct NodeFactRecord {
    pub meta: NodeFactMeta,
    /// 実行木の中で記録された順。
    pub seq: i64,
    pub timestamp_ms: i64,
    pub fact: NodeFact,
}

/// まだ記録していない事実。
#[derive(Debug, Clone, PartialEq)]
pub struct PendingNodeFact {
    pub meta: NodeFactMeta,
    /// 事実が起きた時刻（秒）。
    pub timestamp: f64,
    pub fact: NodeFact,
}

/// 純粋事実の語彙。
#[derive(Debug, Clone, PartialEq)]
pub enum NodeFact {
    /// 副作用: node 実行（attempt）を開始した。
    Started(StartedFact),
    /// `items` のある Fanout の実行が、item ごとの定義を作った。Fanout の NodeExecution に付く。
    ItemDefinitionsCreated(Vec<ItemDefinitionRecord>),
    RepositoryRootObserved(String),
    /// 副作用: provider session を起動して node に attach した。
    SessionAttached(SessionAttachedFact),
    /// 同じ定義の前の NodeExecution の Session を、起動せずに引き継いだ。
    SessionInherited(SessionInheritedFact),
    /// 副作用: command プロセスを起動した。
    CommandSpawned(CommandSpawnedFact),
    /// 観測: プロセスが終了した（突合で発見した喪失も exit_code: None で表す）。
    ProcessExited(ProcessExitedFact),
    /// 観測: provider process の終了とは別に runtime が Node の失敗を確定した。
    RuntimeFailureObserved(RuntimeFailureObservedFact),
    /// 観測: AgentSession の provider 活動状態が変わった。
    AgentActivityObserved(AgentActivityObservedFact),
    /// 人間の行動: Session Node の表示名を変更した。
    SessionNodeRenamed(SessionNodeRenamedFact),
    /// 外部の観測: provider session のタイトルが変わった。
    ProviderSessionTitleObserved(ProviderSessionTitleObservedFact),
    /// 外部入力: 受理された Submit。
    SubmitReceived(SubmitReceivedFact),
    /// 副作用: Session が、会話を引き継いだ呼び出しの今回の指示を受理した。
    SessionContinuationAdmitted(SessionContinuationAdmittedFact),
    /// 副作用: Contract 違反として Submit を拒否した。
    /// 外部入力: provider の Stop。
    StopReceived(StopReceivedFact),
    /// 外部入力の記録: Submit に添付された Artifact（参照と値のみ）。
    ArtifactProduced(ArtifactProducedFact),
    /// 人間の行動: 承認（承認主体は human のみ・却下操作は無い）。
    ApprovalGranted(ApprovalGrantedFact),
    /// 人間の行動: 再実行の指示。
    RetryRequested,
    /// サーバの行動: この NodeExecution は、会話が始まる前の異常終了で止まった Session を、サーバが
    /// 続けて起動し直してできた attempt である。値は、続けて起動し直した回数である。
    ///
    /// 新しい attempt の NodeExecution に、その開始の事実の後で記録する。記録するのは、会話が始まる前の
    /// 異常終了による起動し直し（`ExecutionTree::restart_attempt`）と、この事実を持つ NodeExecution を
    /// 置き換える起動の再試行（`ExecutionTree::restart_for_startup_retry`）だけである。
    /// この事実を持たない NodeExecution は、まだ一度も起動し直していない。利用者の操作でできた attempt には
    /// 記録しないので、そこから数え直しになる。次に起動し直すかは、この回数から決める
    /// （`ExecutionTree::abnormal_exit_restart_wait`）。
    AbnormalExitRestartCounted(AbnormalExitRestartCount),
    /// 人間の行動: 再開の指示。
    ResumeRequested,
    StandaloneSessionNodeCompleted,
    ExecutionCompleted,
    /// 人間の行動: 木の archive（root にのみ受理される）。
    ArchiveRequested(ArchiveRequestedFact),
    /// 人間の行動: 木の restore（root にのみ受理される）。
    RestoreRequested,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveRequestedFact {
    pub archived_at: f64,
}

/// 会話が始まる前の異常終了で止まった Session を、サーバが続けて起動し直した回数。1 回から 4 回である。
///
/// 一度も起動し直していないことは、この値が無いことで表す。0 回と、上限を超える回数は作れない。
/// 回数の上限と、起動し直すまでの待機は、この型だけが決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbnormalExitRestartCount(u32);

impl AbnormalExitRestartCount {
    /// 記録された回数 `count` から作る。1 から 4 でなければ None を返す。
    pub fn new(count: u32) -> Option<Self> {
        (1..=4).contains(&count).then_some(Self(count))
    }

    /// 回数を返す。1 から 4 である。
    pub fn get(self) -> u32 {
        self.0
    }

    /// 続けて起動し直した回数が `previous` の NodeExecution を、もう一度起動し直したときの回数を返す。
    ///
    /// `previous` が None（一度も起動し直していない）なら 1 回を返す。`previous` が 4 回なら、それ以上
    /// 起動し直さないので None を返す。それ以外は、1 を足した回数を返す。
    pub fn next_after(previous: Option<Self>) -> Option<Self> {
        Self::new(previous.map_or(1, |count| count.get() + 1))
    }

    /// この回数目の起動し直しの前に待つ時間を返す。1、2、3、4 回目で、1、2、4、8 秒である。
    pub fn wait_before(self) -> std::time::Duration {
        std::time::Duration::from_secs(1 << (self.0 - 1))
    }
}

/// 新しい NodeExecution を始めるときに、同じ定義の前の NodeExecution の会話を引き継ぐか、捨てるか。
///
/// NodeExecution を始めるときにだけ使い、記録しない。会話を呼び出しの間で再利用する定義かどうかは、
/// 定義が決める（`ResolvedNodeDefinition::conversation_lifetime`）。この指定は、定義が決めないことだけを
/// 表す。会話を再利用しない定義の NodeExecution では、どちらの指定でも、会話を引き継がない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationInheritanceRequest {
    /// 同じ定義の前の NodeExecution に Session があれば、その会話と作業場所を引き継ぐ。
    /// 定義の呼び出しと、起動の再試行で置き換える attempt である。
    Inherit,
    /// 前の会話を捨てて、新しく始める。利用者の再実行か、会話を再開できない Session の作り直しか、
    /// 会話が始まる前の異常終了による起動し直しで置き換える attempt である。
    StartFresh,
}

/// NodeExecution の始まり方。同じ定義の前の NodeExecution の後を継ぐかと、worktree を作るか引き継ぐか。
///
/// NodeExecution を始めるときに決めて、開始の事実に記録する。記録した後は変わらず、定義を参照せずに読める。
/// 後を継ぐかと、worktree を作るか引き継ぐかを、1 つの値で持つ。後を継いでいない NodeExecution が
/// 引き継いだ worktree を持つ組み合わせは作れない。
/// 会話を実際に引き継いだかは、この値では表さない。接続の事実が表す。相手の Session を引き継いだ
/// NodeExecution は `SessionInherited` を、新しい Session を起動した NodeExecution は `SessionAttached` を持つ。
/// この値を記録していない開始の事実は、その事実が持つ worktree を作る `Never` として読む。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversationInheritance {
    /// 会話を引き継がない定義の NodeExecution。
    Never {
        /// この NodeExecution のために作る、専用の worktree。専用の worktree を持たない定義では None。
        worktree: Option<super::IsolatedWorktree>,
    },
    /// 会話を引き継ぐ定義の NodeExecution で、新しい会話で始めた。引き継ぐ相手が無かった呼び出しか、
    /// 前の会話を捨てた attempt である。後の NodeExecution は、この NodeExecution より前の会話を引き継がない。
    Fresh {
        /// この NodeExecution のために作る、専用の worktree。専用の worktree を持たない定義では None。
        worktree: Option<super::IsolatedWorktree>,
    },
    /// 同じ定義の前の NodeExecution `source` の後を継いで始めた。`source` の作業場所で動き、worktree は作らない。
    /// 会話は、`source` の Session で続けられれば引き継ぐ。続けられなければ、同じ作業場所で新しい Session を
    /// 起動する（`ExecutionTree::absent_inherited_session_launch`）。
    Successor {
        /// 後を継ぐ相手。
        source: NodeExecutionId,
        /// 引き継いだ作業場所。
        worktree: InheritedWorktree,
    },
}

impl ConversationInheritance {
    /// 提出より前に届いた Stop を、この NodeExecution の完了の握手に数えるか。
    ///
    /// 会話を引き継ぐ定義の NodeExecution（`Fresh`、`Successor`）では数えない。同じ AgentSession を、
    /// 後の呼び出しが使う。完了するとプロセスを止めるが、利用者が Terminal を開いて起こしたプロセスが
    /// 居れば、次の呼び出しの指示は、そのプロセスに届く。そのプロセスで始まっていた応答の Stop は、
    /// 次の呼び出しの提出より前に届く。提出せずに終えた応答の Stop も、提出より前に届く。どちらも、
    /// この呼び出しの提出をした応答の終わりではない。
    /// 会話を引き継がない定義の NodeExecution（`Never`）では数える。AgentSession を後の呼び出しが
    /// 使わないので、別の呼び出しの応答の Stop が届くことは無い。
    pub(crate) fn stop_before_submit(&self) -> super::StopBeforeSubmit {
        if self.reuses_conversation() {
            super::StopBeforeSubmit::NotCounted
        } else {
            super::StopBeforeSubmit::Counted
        }
    }

    /// 会話を呼び出しの間で再利用する定義の NodeExecution か。
    ///
    /// `Fresh` と `Successor` が当たる。`Never` は当たらない。実際に前の会話を引き継いだかは表さない。
    /// 提出より前の Stop の扱い（[`Self::stop_before_submit`]）が、この値で分かれる。行の Terminal の対象は、
    /// この値では決まらない。実際の接続（`SessionConnections::use_of`）が決める。
    pub(crate) fn reuses_conversation(&self) -> bool {
        match self {
            Self::Never { .. } => false,
            Self::Fresh { .. } | Self::Successor { .. } => true,
        }
    }
}

impl Default for ConversationInheritance {
    fn default() -> Self {
        Self::Never { worktree: None }
    }
}

/// 引き継いだ作業場所。すでにある worktree で、引き継いだ NodeExecution は作らない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InheritedWorktree {
    /// 実行木の worktree。相手の作業場所が、どの NodeExecution の専用の worktree でもなかったときである。
    Root,
    /// 相手の専用の worktree。専用の worktree を持つ定義の NodeExecution が引き継ぐ。
    /// 引き継いだ NodeExecution は、自分の worktree として見せる。
    Own(super::IsolatedWorktree),
    /// 相手の祖先が持つ worktree。専用の worktree を持たない定義の NodeExecution が引き継ぐ。
    /// 引き継いだ NodeExecution は、自分の worktree としては見せない。
    Ancestor(super::IsolatedWorktree),
}

impl ConversationInheritance {
    /// この値が、会話の lifetime が `lifetime`（`ResolvedNodeDefinition::conversation_lifetime`）の定義の
    /// NodeExecution が持てる値かを返す。
    ///
    /// `Transient` の定義では `Never` だけ、`Singleton` の定義では `Fresh` と `Successor` だけが持てる。
    /// `isolated` は、定義が専用の worktree を持つかである。専用の worktree を持つ定義の NodeExecution は、
    /// 必ず専用の worktree を持つ。`Never` と `Fresh` は作る worktree を持ち、`Successor` は相手の専用の
    /// worktree（`InheritedWorktree::Own`）を持つ。専用の worktree を持たない定義の NodeExecution は、
    /// 作る worktree も `Own` も持てない。
    /// 引き継いだ worktree が、相手が実際に持つ worktree と同じかは、ここでは確かめない。
    /// 相手を読める `ExecutionTree::push_started_node` が決めた値の記録である。
    pub fn conforms_to(&self, lifetime: super::SessionLifetime, isolated: bool) -> bool {
        let worktree_conforms = match self {
            Self::Never { worktree } | Self::Fresh { worktree } => worktree.is_some() == isolated,
            Self::Successor { worktree, .. } => {
                matches!(worktree, InheritedWorktree::Own(_)) == isolated
            }
        };
        worktree_conforms
            && matches!(
                (self, lifetime),
                (Self::Never { .. }, super::SessionLifetime::Transient)
                    | (
                        Self::Fresh { .. } | Self::Successor { .. },
                        super::SessionLifetime::Singleton
                    )
            )
    }

    /// 後を継ぐ相手。`Successor` だけが返す。
    pub fn source(&self) -> Option<&NodeExecutionId> {
        match self {
            Self::Successor { source, .. } => Some(source),
            _ => None,
        }
    }

    /// 起動の準備で作る worktree。`Never` と `Fresh` が持つ worktree である。
    pub fn worktree_to_create(&self) -> Option<&super::IsolatedWorktree> {
        match self {
            Self::Never { worktree } | Self::Fresh { worktree } => worktree.as_ref(),
            Self::Successor { .. } => None,
        }
    }

    /// NodeExecution が自分の worktree として見せる worktree。Artifact と Node の表の行に載せる。
    /// 作る worktree と、引き継いだ相手の専用の worktree（`InheritedWorktree::Own`）である。
    pub fn own_worktree(&self) -> Option<&super::IsolatedWorktree> {
        match self {
            Self::Successor {
                worktree: InheritedWorktree::Own(worktree),
                ..
            } => Some(worktree),
            _ => self.worktree_to_create(),
        }
    }

    /// NodeExecution の作業場所の worktree を決める。実行木の worktree が作業場所のときは None を返す。
    ///
    /// `chain` には、NodeExecution 自身から root へ向かう順に、各 NodeExecution の値を渡す。
    /// 作る worktree を持つ NodeExecution か、後を継いだ NodeExecution（`Successor`）の、最初に
    /// 行き着いたほうで決まる。作る worktree を持つ NodeExecution では、その worktree を返す。
    /// `Successor` では、引き継いだ worktree を返し、それより上の NodeExecution は見ない。
    /// 引き継いだ作業場所が `InheritedWorktree::Root` のときと、どちらにも行き着かないときは None を返す。
    /// 実行木が、読み込んだ NodeExecution から作業場所を決めるときは、どこでもここを通す。
    /// 作業場所の path を決めるとき（[`Self::effective_worktree_path`]）も、後を継ぐ NodeExecution が
    /// 引き継ぐ worktree を決めるとき（`ExecutionTree` が NodeExecution を始める操作）も同じである。
    pub(crate) fn effective_worktree<'a>(
        chain: impl IntoIterator<Item = &'a ConversationInheritance>,
    ) -> Option<&'a super::IsolatedWorktree> {
        match Self::try_effective_worktree(chain.into_iter().map(Ok::<_, std::convert::Infallible>))
        {
            Ok(tree) => tree,
            Err(never) => match never {},
        }
    }

    /// 祖先の値を引けないことがある列から、NodeExecution の作業場所の worktree を決める。
    ///
    /// 決め方は [`Self::effective_worktree`] と同じである。作業場所が決まったら、それより上の値は引かない。
    /// 決まる前に、値を引くのに失敗したら、その失敗を返す。
    pub(crate) fn try_effective_worktree<'a, E>(
        chain: impl IntoIterator<Item = Result<&'a ConversationInheritance, E>>,
    ) -> Result<Option<&'a super::IsolatedWorktree>, E> {
        for inheritance in chain {
            if let std::ops::ControlFlow::Break(tree) = inheritance?.resolve_worktree() {
                return Ok(tree);
            }
        }
        Ok(None)
    }

    /// NodeExecution の作業場所の path を決める。
    ///
    /// 作業場所の worktree（[`Self::effective_worktree`]）の path を返す。実行木の worktree が作業場所の
    /// ときは `root_worktree_path` を返す。
    pub fn effective_worktree_path<'a>(
        root_worktree_path: &'a str,
        chain: impl IntoIterator<Item = &'a ConversationInheritance>,
    ) -> &'a str {
        Self::effective_worktree(chain).map_or(root_worktree_path, |tree| tree.path.as_str())
    }

    pub(crate) fn resolve_worktree(
        &self,
    ) -> std::ops::ControlFlow<Option<&super::IsolatedWorktree>> {
        use std::ops::ControlFlow::{Break, Continue};
        match self {
            Self::Successor {
                worktree: InheritedWorktree::Root,
                ..
            } => Break(None),
            Self::Successor {
                worktree: InheritedWorktree::Own(tree) | InheritedWorktree::Ancestor(tree),
                ..
            }
            | Self::Fresh {
                worktree: Some(tree),
            }
            | Self::Never {
                worktree: Some(tree),
            } => Break(Some(tree)),
            Self::Fresh { worktree: None } | Self::Never { worktree: None } => Continue(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StartedFact {
    /// この NodeExecution が実行する Node の定義。
    pub definition_id: NodeDefinitionId,
    /// NodeExecution の、会話と worktree の始まり方。
    pub inheritance: ConversationInheritance,
    /// 実行木上の親参照。root の started のみ None。
    pub parent: Option<ExecutionParentRef>,
    /// root の started のみが持つ、木の実行構成。
    pub root: Option<Box<TreeRootFact>>,
}

/// 木の実行構成。root node の started に記録され、fold が木全体を導出する
/// 唯一の入力になる（定義 snapshot / worktree 参照 / 実行設定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionTreeLaunch {
    Workflow,
    Session,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeRootFact {
    pub repository_root: Option<String>,
    /// workspace の同定子。terminal surface の owner 鍵になるため、呼び出し側が
    /// 指定した値を保持し、worktree_path から復元時に導出しない。
    pub workspace_identity: String,
    /// 実行木が所属する worktree の正規化済みパス。
    pub worktree_path: String,
    pub request: String,
    pub workflow_name: String,
    /// 実行が従う workflow 定義。Node の定義の ID を含む。
    pub definition: Option<ResolvedWorkflowDefinition>,
    pub launched_as: ExecutionTreeLaunch,
}

impl TreeRootFact {
    pub(crate) fn valid_worktree_path(path: &str) -> bool {
        !path.trim().is_empty()
    }

    pub fn without_definition(&self) -> Self {
        Self {
            repository_root: self.repository_root.clone(),
            workspace_identity: self.workspace_identity.clone(),
            worktree_path: self.worktree_path.clone(),
            request: self.request.clone(),
            workflow_name: self.workflow_name.clone(),
            definition: None,
            launched_as: self.launched_as,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionExecutionTreeRootFactsError {
    SessionId,
    WorkspaceIdentity,
    WorktreePath,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionExecutionTreeRootFacts {
    pub meta: NodeFactMeta,
    pub started: NodeFact,
    pub attached: NodeFact,
    pub node_completed: NodeFact,
}

impl SessionExecutionTreeRootFacts {
    /// 単独の Session の実行木を始める事実を作る。
    ///
    /// `definition_id` は、この Session の定義に振る ID である。
    pub fn new(
        session_id: impl Into<String>,
        definition_id: NodeDefinitionId,
        workspace_identity: impl Into<String>,
        worktree_path: impl Into<String>,
        provider: ProviderKind,
        repository_root: Option<String>,
    ) -> Result<Self, SessionExecutionTreeRootFactsError> {
        let session_id = session_id.into();
        let session_id = session_id.trim();
        let node_execution_id = NodeExecutionId::new(session_id.to_string())
            .map_err(|_| SessionExecutionTreeRootFactsError::SessionId)?;
        let workspace_identity = workspace_identity.into();
        if workspace_identity.trim().is_empty() {
            return Err(SessionExecutionTreeRootFactsError::WorkspaceIdentity);
        }
        let worktree_path = worktree_path.into();
        if !TreeRootFact::valid_worktree_path(&worktree_path) {
            return Err(SessionExecutionTreeRootFactsError::WorktreePath);
        }
        let node_name = "session".to_string();
        let meta = NodeFactMeta {
            tree_id: session_id.to_string(),
            node_execution_id,
            parent_id: None,
            node_name: node_name.clone(),
            kind: NodeKindName::Session,
            attempt: 1,
        };
        Ok(Self {
            meta,
            started: NodeFact::Started(StartedFact {
                definition_id: definition_id.clone(),
                inheritance: ConversationInheritance::default(),
                parent: None,
                root: Some(Box::new(TreeRootFact {
                    repository_root,
                    workspace_identity,
                    worktree_path,
                    request: String::new(),
                    workflow_name: node_name.clone(),
                    definition: Some(ResolvedWorkflowDefinition::single_session(
                        definition_id,
                        provider,
                    )),
                    launched_as: ExecutionTreeLaunch::Session,
                })),
            }),
            attached: NodeFact::SessionAttached(SessionAttachedFact {
                session_id: session_id.to_string(),
                provider_session_id: None,
                transcript_ref: None,
                initial_instruction_admitted: false,
            }),
            node_completed: NodeFact::StandaloneSessionNodeCompleted,
        })
    }

    pub fn into_facts(self) -> [(NodeFactMeta, NodeFact); 3] {
        [
            (self.meta.clone(), self.started),
            (self.meta.clone(), self.attached),
            (self.meta, self.node_completed),
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionAttachedFact {
    pub session_id: String,
    /// provider CLI 側の session 識別子（実世界突合の鍵）。
    pub provider_session_id: Option<String>,
    /// 会話の正本（provider transcript）への参照。
    pub transcript_ref: Option<String>,
    /// attach 時に初回指示の送信が受理済みか（workflow の子 node のみ真になりうる）。
    pub initial_instruction_admitted: bool,
}

/// NodeExecution が、同じ定義の前の NodeExecution の Session を引き継いだ事実。
///
/// 引き継いだ NodeExecution に付く。プロセスの起動も、provider の会話の関連付けも、
/// 初回の指示の受理も表さない。Session をいま使っている NodeExecution が変わったことだけを表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInheritedFact {
    /// 引き継いだ Session の ID。
    pub session_id: String,
    /// 引き継いだ相手。引き継ぐ直前まで、その Session を使っていた NodeExecution である。
    /// 事実を反映するとき（`SessionConnections::inherit`）に、その Session をいま使っている NodeExecution が
    /// この相手であることを確かめる。記録するときも、再生するときも同じである。
    pub source: NodeExecutionId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionContinuationAdmittedFact {
    pub session_id: String,
    /// 続行指示の識別子（[`SessionContinuationAdmittedFact::call_request_id`]）。同じ識別子の再送を session 側で拒む鍵。
    pub request_id: String,
}

impl SessionContinuationAdmittedFact {
    /// Session `session_id` が、NodeExecution `node_execution_id` への今回の呼び出しの指示を
    /// 受け付けたことを記録する識別子を作る。
    /// `workflow-call-continuation-<Session の ID>-<NodeExecution の ID>` である。
    pub fn call_request_id(session_id: &str, node_execution_id: &NodeExecutionId) -> String {
        format!(
            "workflow-call-continuation-{session_id}-{}",
            node_execution_id.as_str()
        )
    }

    /// この受理が、NodeExecution `node_execution_id` への今回の呼び出しの指示の受理かを返す。
    pub fn admits_call(&self, node_execution_id: &NodeExecutionId) -> bool {
        self.request_id == Self::call_request_id(&self.session_id, node_execution_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpawnedFact {
    pub display_command: String,
    pub shell: Option<String>,
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessExitedFact {
    /// OS の exit code。reconciliation の突合で喪失を発見した場合は None。
    pub exit_code: Option<i32>,
    /// 正常終了した command の結果 summary。出力本体はこの事実に含めない。
    pub result_summary: Option<String>,
    pub failure_reason: Option<String>,
    pub failure_kind: Option<NodeExecutionFailureKind>,
}

impl ProcessExitedFact {
    pub fn is_abnormal(&self) -> bool {
        self.exit_code != Some(0) || self.failure_reason.is_some() || self.failure_kind.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeFailureObservedFact {
    pub reason: String,
    pub failure_kind: NodeExecutionFailureKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentActivityObservedFact {
    pub activity: crate::domain::agent_session::AgentSessionActivity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionNodeRenamedFact {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSessionTitleObservedFact {
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmitReceivedFact {
    pub request_id: Option<String>,
}

/// 実行木が、provider の Stop を受け付けた事実。
#[derive(Debug, Clone, PartialEq)]
pub struct StopReceivedFact {
    pub result_summary: Option<String>,
    pub token_usage: Option<TokenUsage>,
    /// Stop を受けた後の Session の活動。Stop を受けたときに、会話の進み具合から決めた値である
    /// （`ConversationProgresses::stopped`）。親が応答を終えても、サブエージェントが動作中か、
    /// サブエージェントが利用者の許可を待っている Session は、`AwaitingInstruction` にならない。
    /// この値を持たない古い記録は、`AwaitingInstruction` として読む。
    pub activity_after_stop: crate::domain::agent_session::AgentSessionActivity,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactProducedFact {
    pub contract: Option<String>,
    pub value: super::WorkflowValue,
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalGrantedFact {
    pub comment: Option<String>,
}

impl PendingNodeFact {
    /// 事実の列 `facts` が、NodeExecution の新しい attempt を始めるかを決める。
    ///
    /// 再実行の指示（`RetryRequested`）を含むときに始める。失敗しない。
    pub fn starts_new_attempt(facts: &[Self]) -> bool {
        facts
            .iter()
            .any(|fact| matches!(fact.fact, NodeFact::RetryRequested))
    }
}

impl NodeFact {
    /// 実行木を終わりの状態にする事実なら、その状態を返す。
    /// 該当する事実は、実行木の完了だけである。
    pub fn terminal_state(&self) -> Option<super::RuntimeExecutionState> {
        match self {
            Self::ExecutionCompleted => Some(super::RuntimeExecutionState::Completed),
            _ => None,
        }
    }

    /// NodeExecution を Session に接続する事実なら、接続する Session の ID を返す。
    /// 該当する事実は、接続（`SessionAttached`）と引き継ぎ（`SessionInherited`）だけである。
    pub fn connecting_session_id(&self) -> Option<&str> {
        match self {
            Self::SessionAttached(fact) => Some(&fact.session_id),
            Self::SessionInherited(fact) => Some(&fact.session_id),
            _ => None,
        }
    }
}
