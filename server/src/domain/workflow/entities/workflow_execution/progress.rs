use std::collections::BTreeMap;

use super::*;
use crate::domain::workflow::contract as workflow_contract;
use crate::domain::workflow::services::secret_masker;
use crate::domain::workflow::services::{prompt_composition, reference};
use crate::domain::workflow::value_objects::AbnormalExitRestartCount;
use crate::domain::workflow::{
    ContractValidationResult, EnvironmentVariableName, IsolatedWorktree, NodeExecutionFailureKind,
    NodeExecutionId, NodeProcessPresence, ResolvedWorkflowDefinition, RuntimeFailureObservedFact,
    WorkflowError, WorkflowValue,
};

/// 起動の再試行で、失敗した NodeExecution をどう起動し直すか。
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "再試行の結果はスタブが定める値の型で返す"
)]
pub enum StartupRetryRestart {
    /// 起動し直さない。
    NotRestarted,
    /// 専用の worktree を持つ合成子を、子の起動の準備からやり直す。
    PrepareComposite(CompositePreparation),
    /// 葉を新しい attempt に置き換えて起動し直す。
    Restarted(RestartedNodeAttempt),
}

/// Node を起動する前に、その Node の worktree をどう用意するか。
#[derive(Debug, Clone, PartialEq)]
pub enum NodeWorktreePreparation {
    /// 今は起動の準備をしない Node である。
    Skip,
    /// すでにある作業場所をそのまま使う。親の作業場所である。
    Inherited,
    /// 専用の worktree `worktree` を、親の worktree `parent_worktree_path` から分けて用意する。
    Isolated {
        worktree: IsolatedWorktree,
        parent_worktree_path: String,
    },
}

/// 葉の NodeExecution を起動する内容。
#[derive(Debug, Clone, PartialEq)]
pub enum LeafLaunch {
    /// Command を起動する。
    Command {
        /// Command を動かす worktree の path。
        worktree_path: String,
        /// 定義の `run` に書いた文字列。書いたとおりで、値の埋め込みは無い。
        command: String,
        /// 定義の `env` を解決した環境変数。名前から値を引く。
        definition_env: BTreeMap<EnvironmentVariableName, String>,
        /// 起動する NodeExecution の attempt。
        attempt: u32,
        /// Node が出す Artifact の契約。
        contract: Option<String>,
    },
    /// この葉は起動せず、値を Node の失敗として記録する。
    ///
    /// ほかの葉の起動は続ける。
    FailNode(WorkflowError),
    /// 新しい Session を起動する候補である。起動する内容は、開始時の本文を読んでから、
    /// `StartedPrompts::session_leaf_launch` が作る。
    Session(SessionLeafCandidate),
    /// 引き継ぐ相手がある Session である。起動する内容は、相手のプロセスが居るかを観測してから、
    /// [`ExecutionTree::inherited_session_start`] が決める。
    InheritedSession(InheritedSessionCandidate),
}

/// 新しい Session を起動する葉。[`ExecutionTree::leaf_launch`] と
/// [`ExecutionTree::absent_inherited_session_launch`] だけが作る。
#[derive(Debug, Clone, PartialEq)]
pub struct SessionLeafCandidate {
    leaf: LeafStart,
    worktree_path: String,
}

impl SessionLeafCandidate {
    pub(super) fn launch_parts(&self) -> (&LeafStart, &str) {
        (&self.leaf, &self.worktree_path)
    }
}

/// 引き継ぐ相手がある葉と、起動の前に観測する相手。[`ExecutionTree::leaf_launch`] だけが作る。
#[derive(Debug, Clone, PartialEq)]
pub struct InheritedSessionCandidate {
    leaf: LeafStart,
    source: NodeExecutionId,
    session_id: String,
    worktree_path: String,
}

impl InheritedSessionCandidate {
    /// 引き継ぐ相手（[`ExecutionTree::inheritance_source`]）の NodeExecution。
    /// プロセスが居るかは、この NodeExecution について観測する。
    pub fn source(&self) -> &NodeExecutionId {
        &self.source
    }

    /// 引き継ぐ AgentSession の ID。相手の終わりで、この AgentSession を止める処理が残っていれば、
    /// 呼び出し元は、それが終わるのを待ってから、プロセスが居るかを観測する。
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
}

/// Session に渡す続きの指示。
///
/// 続きの指示は、引き継ぐ相手の Session に渡す今回の呼び出しの指示である。
/// 宛先の Session、指示の対象の NodeExecution、指示の本文を、1 つの値に結び付ける。
/// 本文は、その呼び出しの提出先を書き込んで、実行木が作る（
/// [`ExecutionTree::absent_inherited_session_launch`]、[`ExecutionTree::inherited_session_start`]）。
/// 作れるのは実行木だけである。Session に渡す操作も、AgentSession が受理する操作も、この値を
/// そのまま受け取るので、呼び出し元は、宛先と、指示の対象と、本文を、別の組み合わせに差し替えられない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionContinuation {
    pub(super) session_id: String,
    /// 指示の対象の NodeExecution。会話を引き継いだ、今回の呼び出しの NodeExecution である。
    pub(super) node_execution_id: NodeExecutionId,
    pub(super) instruction: String,
}

impl SessionContinuation {
    /// 指示を渡す Session の ID。
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// 指示の対象の NodeExecution。プロセスを起こす相手も、受け付けを確かめる相手も、この値から決める。
    pub fn node_execution_id(&self) -> &NodeExecutionId {
        &self.node_execution_id
    }

    /// 宛先の Session がこの指示を受け付けたことを記録する識別子。
    /// 規則は [`crate::domain::workflow::SessionContinuationAdmittedFact::call_request_id`] が持つ。
    /// AgentSession は、これで受理を識別する。
    pub fn request_id(&self) -> String {
        crate::domain::workflow::SessionContinuationAdmittedFact::call_request_id(
            self.session_id(),
            self.node_execution_id(),
        )
    }

    /// Session に渡す指示の本文。
    pub fn instruction(&self) -> &str {
        &self.instruction
    }
}

/// 引き継ぐ相手がある葉について、相手のプロセスが居るかと、相手と今回の呼び出しの作業場所から決めた結果。
#[derive(Debug, Clone, PartialEq)]
pub enum InheritedSessionStart {
    /// 起動する内容が決まった。相手の Session を続けて使う（[`InheritedSessionLaunch::Continue`]）。
    /// 相手のプロセスが居れば、そのプロセスに今回の指示が届く。
    /// 起動する内容を表す型は [`InheritedSessionLaunch`] の 1 つだけで、呼び出し元は組み替えない。
    Decided(InheritedSessionLaunch),
    /// 相手のプロセスが居ないと確かめられた。起動する内容は、会話と作業場所を観測してから、
    /// [`ExecutionTree::absent_inherited_session_launch`] が決める。
    Absent(AbsentInheritedSession),
    /// 相手のプロセスが居ないと確かめられておらず、相手の作業場所が今回の呼び出しの作業場所と違う。
    /// 居るプロセスは、相手の作業場所で動いているので、今回の指示を渡さない。呼び出し元は、相手の
    /// AgentSession のプロセスを止め、止めた後にプロセスが居るかを読み直す。読み直した値から
    /// [`DisplacedInheritedSession::stopped`] が、相手のプロセスが居ないと確かめられた葉を作る。その後は、
    /// 相手のプロセスが居ないときと同じ手順で、起動する内容を決める。
    Displaced(DisplacedInheritedSession),
}

/// 引き継ぐ相手がある葉のうち、相手のプロセスが、今回の呼び出しと違う作業場所で居るかもしれないもの。
/// [`ExecutionTree::inherited_session_start`] だけが作る。
///
/// 相手のプロセスは、相手の NodeExecution の完了の後に、利用者が Terminal を開いて起こしたものである。
/// 止めるのは、相手の NodeExecution が完了したときに止めたのと同じ AgentSession のプロセスである。
/// 止めた後に同じ会話で起こすプロセスは、今回の呼び出しの作業場所で動く。
#[derive(Debug, Clone, PartialEq)]
pub struct DisplacedInheritedSession(InheritedSessionCandidate);

impl DisplacedInheritedSession {
    /// プロセスを止める AgentSession の ID。引き継ぐ Session である。
    pub fn session_id(&self) -> &str {
        &self.0.session_id
    }

    /// プロセスを止める AgentSession を、いま使っている NodeExecution。引き継ぐ相手である。
    /// AgentSession は、いま使っている NodeExecution を名指しした停止だけを受け付ける。
    pub fn source(&self) -> &NodeExecutionId {
        &self.0.source
    }

    /// 相手のプロセスを止めた後に読み直した `presence` から、相手のプロセスが居ないと確かめられた葉を返す。
    ///
    /// `presence` は、相手（[`Self::source`]）のプロセスが居るかを、止めた後に読み直した値である。
    /// 居ないと確かめられた（`ConfirmedAbsent`）ときだけ、[`AbsentInheritedSession`] を返す。
    /// 止める操作が成功したことは、居ないことの根拠にしない。居ないことは、観測した値だけが決める。
    /// 居る（`Live`）ときと、居るか分からない（`Unknown`）ときは、
    /// [`LeafLaunchRejection::InheritedProcessRemains`] で失敗する。相手の作業場所で動くプロセスが
    /// 残っているかもしれないのに、同じ会話のプロセスを今回の呼び出しの作業場所で起こさないためである。
    /// 失敗は、この葉の起動の失敗になり、引き継ぎの接続は記録されない。
    pub fn stopped(
        self,
        presence: NodeProcessPresence,
    ) -> Result<AbsentInheritedSession, LeafLaunchRejection> {
        match presence {
            NodeProcessPresence::ConfirmedAbsent => Ok(AbsentInheritedSession(self.0)),
            NodeProcessPresence::Live | NodeProcessPresence::Unknown => {
                Err(LeafLaunchRejection::InheritedProcessRemains)
            }
        }
    }
}

/// 引き継ぐ相手がある葉のうち、相手のプロセスが居ないと確かめられ、まだ Session を接続していないもの。
/// [`ExecutionTree::inherited_session_start`] と [`DisplacedInheritedSession::stopped`] だけが作る。
/// どちらも、プロセスが居ないと観測した値（`NodeProcessPresence::ConfirmedAbsent`）からだけ作る。
#[derive(Debug, Clone, PartialEq)]
pub struct AbsentInheritedSession(InheritedSessionCandidate);

impl AbsentInheritedSession {
    /// 引き継ぐ Session の ID。再開できる会話が残っているかは、この Session について観測する。
    pub fn session_id(&self) -> &str {
        &self.0.session_id
    }

    /// 今回の呼び出しの作業場所の path（[`ExecutionTree::execution_worktree_path`]）。相手の作業場所ではない。
    /// 作業場所が在るかは、この path について観測する。相手が使った worktree が在るかは観測しない。
    pub fn worktree_path(&self) -> &str {
        &self.0.worktree_path
    }
}

/// 引き継ぐ相手がある葉を起動する内容。相手のプロセスが居るときも、居ないときも、この型で表す。
#[derive(Debug, Clone, PartialEq)]
pub enum InheritedSessionLaunch {
    /// 新しい Session を起動せず、相手の Session に、今回の呼び出しの指示を渡す。
    Continue(SessionContinuation),
    /// 会話を続けられない。新しい Session を起動する候補である。
    StartSession(SessionLeafCandidate),
    /// 今回の呼び出しの作業場所が無いので、プロセスを起こさない。
    ///
    /// 相手の Session を NodeExecution に接続だけして（[`ExecutionTree::attach_inherited_session`]）、
    /// 起動の失敗（[`SessionWorkplaceUnavailable::failure`]）を、その NodeExecution に記録する。
    /// 指示は渡さない。
    WorktreeUnavailable(SessionWorkplaceUnavailable),
}

/// 会話を引き継ぐ呼び出しの作業場所が無くて、プロセスを起こせない NodeExecution。
///
/// 作るのは実行木だけである（[`ExecutionTree::absent_inherited_session_launch`]）。記録する起動の失敗は、
/// この値が決める。呼び出し元は、失敗を選べず、別の失敗と組み合わせられない。
#[derive(Debug, Clone, PartialEq)]
pub struct SessionWorkplaceUnavailable {
    node_execution_id: NodeExecutionId,
}

impl SessionWorkplaceUnavailable {
    /// プロセスを起こせない NodeExecution。
    pub fn node_execution_id(&self) -> &NodeExecutionId {
        &self.node_execution_id
    }

    /// その NodeExecution に記録する起動の失敗。[`LeafLaunchRejection::WorktreeUnavailable`] である。
    /// 業務の失敗なので、起動の再試行の対象にならない。
    pub fn failure(&self) -> LeafLaunchRejection {
        LeafLaunchRejection::WorktreeUnavailable
    }
}

impl InheritedSessionLaunch {
    /// この起動の内容で、相手の Session を接続する NodeExecution。新しい Session を起動するときは None。
    ///
    /// 相手の Session に指示を渡すときも、作業場所が無くてプロセスを起こさないときも、相手の Session を
    /// 接続する。どの NodeExecution に引き継ぎの接続を記録するかは、ここが決める。呼び出し元は、
    /// 返った NodeExecution について [`ExecutionTree::attach_inherited_session`] を呼ぶ。
    pub fn inheriting_node(&self) -> Option<&NodeExecutionId> {
        match self {
            Self::Continue(continuation) => Some(&continuation.node_execution_id),
            Self::WorktreeUnavailable(unavailable) => Some(unavailable.node_execution_id()),
            Self::StartSession(_) => None,
        }
    }
}

/// 葉を起動する内容を決められなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeafLaunchRejection {
    /// 起動する Node `node_name` が workflow 定義に無い。
    Undefined { node_name: String },
    /// 起動する worktree の path を決められない。
    WorktreeUnavailable,
    /// Command として起動する Node `node_name` が Command の定義でない。
    NotCommand { node_name: String },
    /// Session として起動する Node `node_name` が Session の定義でない。
    NotSessionNode { node_name: String },
    /// Session の `prompts` のファイルの本文を引けず、起動する内容を作れない。値はその失敗の文言。
    InitialInstruction(String),
    /// 実行木の ID が、実行木の ID の形でない。Session の宛先にできない。
    InvalidExecutionTreeId,
    /// 会話を引き継ぐ相手のプロセスを止めた後も、そのプロセスが居ないと確かめられない。
    /// 相手の作業場所で動くプロセスが残っているかもしれないので、同じ会話のプロセスを起こせない。
    InheritedProcessRemains,
}

impl std::fmt::Display for LeafLaunchRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Undefined { node_name } => write!(f, "node '{node_name}' is undefined"),
            Self::WorktreeUnavailable => f.write_str("execution worktree is unavailable"),
            Self::NotCommand { node_name } => write!(f, "node '{node_name}' is not a command"),
            Self::NotSessionNode { node_name } => {
                write!(f, "Node '{node_name}' is not a Session Node")
            }
            Self::InitialInstruction(reason) => f.write_str(reason),
            Self::InvalidExecutionTreeId => f.write_str("execution tree id is invalid"),
            Self::InheritedProcessRemains => {
                f.write_str("inherited session process is not confirmed absent")
            }
        }
    }
}

impl From<LeafLaunchRejection> for WorkflowError {
    /// worktree を決められない、Command の定義でない、引き継ぐ相手のプロセスが居ないと確かめられない
    /// ときは `InvalidState`、定義が正しくないときは `Validation` にする。文言は [`LeafLaunchRejection`] の
    /// 表示である。
    fn from(rejection: LeafLaunchRejection) -> Self {
        match rejection {
            LeafLaunchRejection::WorktreeUnavailable
            | LeafLaunchRejection::NotCommand { .. }
            | LeafLaunchRejection::InvalidExecutionTreeId
            | LeafLaunchRejection::InheritedProcessRemains => {
                Self::invalid_state(rejection.to_string())
            }
            LeafLaunchRejection::Undefined { .. }
            | LeafLaunchRejection::NotSessionNode { .. }
            | LeafLaunchRejection::InitialInstruction(_) => Self::validation(rejection.to_string()),
        }
    }
}

/// Submit で受け取った成果。値は契約で検証し、秘密を伏せた後のものである。
///
/// [`SubmittedOutput::validate`] だけが作り、検証に使った定義の ID を持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct SubmittedOutput {
    definition_id: NodeDefinitionId,
    contract: String,
    artifact: WorkflowValue,
    result: Option<String>,
}

impl SubmittedOutput {
    /// 定義 `definition_id` の Node に提出された成果 `value` を、Contract `contract` で検証し、
    /// 秘密の値 `secrets` を伏せた成果にする。
    ///
    /// 先に、提出された Contract が定義の宣言と合うかを `workflow` で確かめ、合わなければ
    /// `ResolvedWorkflowDefinition::check_artifact_contract` の失敗をそのまま返す。
    /// 次に、秘密を伏せた値を `workflow` の schema で検証する。Contract の schema が無いか、
    /// 値が schema を満たさないときは、その違反を `WorkflowError` にして失敗する。
    pub fn validate(
        workflow: &ResolvedWorkflowDefinition,
        definition_id: &NodeDefinitionId,
        contract: String,
        value: WorkflowValue,
        secrets: &[String],
    ) -> Result<Self, WorkflowError> {
        workflow.check_artifact_contract(definition_id, &contract)?;
        let redacted = secret_masker::mask_sensitive_artifact(&contract, value, secrets);
        match workflow_contract::validate_artifact_value(workflow.schemas(), &contract, redacted) {
            ContractValidationResult::Valid { artifact, result } => Ok(Self {
                definition_id: definition_id.clone(),
                contract,
                artifact,
                result,
            }),
            ContractValidationResult::Invalid(violation) => Err(violation.into()),
        }
    }
}

/// Submit を受け付けた結果。
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedSubmission {
    /// 記録する事実。Submit、成果、完了の握手の順に並ぶ。
    pub facts: Vec<PendingNodeFact>,
    /// 完了の握手による実行木の前進。握手をしないときと、握手で前進しないときは持たない。
    pub advance: Option<ExecutionAdvanceDecision>,
}

impl ProviderStopRejection {
    /// 実行木 `tree_id` の NodeExecution `node_execution_id` への、AgentSession `agent_session_id` の
    /// Stop を受け付けなかった失敗にする。
    ///
    /// NodeExecution が無いとき、AgentSession が NodeExecution の持ち主でないときは
    /// `WorkflowError::InvalidState`、それ以外は元の失敗をそのまま返す。
    pub fn into_workflow_error(
        self,
        tree_id: &str,
        node_execution_id: &NodeExecutionId,
        agent_session_id: &str,
    ) -> WorkflowError {
        match self {
            Self::NodeExecutionNotFound => WorkflowError::invalid_state(format!(
                "node execution '{node_execution_id}' is not part of workflow '{tree_id}'"
            )),
            Self::SessionDoesNotOwnAttempt => WorkflowError::invalid_state(format!(
                "AgentSession '{agent_session_id}' does not own node execution '{node_execution_id}'"
            )),
            Self::Workflow(error) => error,
        }
    }
}

/// サーバの起動時の続きで、途切れた前進を 1 つ進めた結果。
#[derive(Debug, Clone, PartialEq)]
pub enum ReconciliationStep {
    /// 専用の worktree を持つ合成子なので、前進を適用せず、子の起動の準備に回す。
    PrepareComposite(CompositePreparation),
    /// 前進を適用した。
    Applied(AppliedAdvance),
}

impl ExecutionTree {
    /// 開始した実行木が進んでいることを確かめる。
    ///
    /// 進まない実行木では `WorkflowError::InvalidState`
    /// （`execution tree '<実行木の ID>' is not active`）で失敗する。
    pub fn ensure_active(&self) -> Result<(), WorkflowError> {
        if !self.is_active() {
            return Err(WorkflowError::invalid_state(format!(
                "execution tree '{}' is not active",
                self.runtime.id
            )));
        }
        Ok(())
    }

    /// 版を読んだときの実行木 `before` から作ったこの候補を、遷移の結果 `outcome` と事実 `facts` とともに
    /// 記録してよいかを決め、記録した後に止める Session を返す。
    ///
    /// 遷移を適用した（`TransitionOutcome::Applied`）のに状態が `before` から変わらず、事実があるときは
    /// 記録できず、`WorkflowError::InvalidState`
    /// （`invalid control-plane transaction preparation: EventWithoutStateChange`）で失敗する。
    /// 止める Session は [`Self::newly_terminal_sessions_since`] が返すものである。
    pub fn admit_recorded_transition(
        &self,
        before: &ExecutionTree,
        outcome: &TransitionOutcome,
        facts: &[PendingNodeFact],
    ) -> Result<Vec<NewlyTerminalSession>, WorkflowError> {
        if before == self && *outcome == TransitionOutcome::Applied && !facts.is_empty() {
            return Err(WorkflowError::invalid_state(
                "invalid control-plane transaction preparation: EventWithoutStateChange",
            ));
        }
        Ok(self.newly_terminal_sessions_since(before))
    }

    /// Session `session_id` をいま使っている NodeExecution の ID を返す。
    ///
    /// 接続と引き継ぎを、記録した順に反映した値である（`SessionConnections::current_node`）。
    /// その Session を接続した NodeExecution が無ければ None を返す。
    pub fn session_current_node(&self, session_id: &str) -> Option<&NodeExecutionId> {
        self.session_connections.current_node(session_id)
    }

    /// 実行木の、NodeExecution と Session の接続。接続を持つのは、これだけである。
    pub fn session_connections(&self) -> &crate::domain::workflow::SessionConnections {
        &self.session_connections
    }

    /// NodeExecution `node_execution_id` が接続している Session の ID（`SessionConnections::session_of`）。
    ///
    /// NodeExecution は接続を持たない。実行木の中でも外でも、接続はここから読む。
    pub fn connected_session(&self, node_execution_id: &NodeExecutionId) -> Option<&str> {
        self.session_connections.session_of(node_execution_id)
    }

    /// 実行木が接続している Session の ID と、その Session をいま使っている NodeExecution の ID を返す。
    ///
    /// Session ごとに一度だけ返す。いま使っている NodeExecution は [`Self::session_current_node`] である。
    /// 返す並びは、いま使っている NodeExecution の並びである。
    pub fn attached_sessions(&self) -> impl Iterator<Item = (&NodeExecutionId, &str)> {
        self.runtime.node_executions.iter().filter_map(|node| {
            let id = self.connected_session(&node.id)?;
            (self.session_current_node(id) == Some(&node.id)).then_some((&node.id, id))
        })
    }

    /// NodeExecution `node` を、利用者が Retry できるか。`presence` は、その process の有無である。
    ///
    /// Retry できるのは、終わっていない Command と、Session を接続していない、終わっていない Session で、
    /// process が居ないと確かめられているものである（`NodeExecutionStatus::can_retry`）。
    /// Session の起動に一度も成功していない NodeExecution は、開く Terminal が無い。利用者は、
    /// Retry で新しい attempt を作って進める。
    pub fn can_retry_node(
        &self,
        node: &RuntimeNodeExecution,
        presence: NodeProcessPresence,
    ) -> bool {
        node.can_retry(presence, self.connected_session(&node.id).is_some())
    }

    /// NodeExecution `node_execution_id` の、利用者による再実行で、在るかを確かめる worktree の path を返す。
    ///
    /// `presence` は、その NodeExecution の process の有無である。Retry できる NodeExecution
    /// （[`Self::can_retry_node`]）でなければ `WorkflowError::InvalidState`
    /// （`Only an unfinished Command without a process can be retried. A Session can be retried only before it starts.`）、
    /// worktree の path を決められないときは `WorkflowError::InvalidState`
    /// （`execution worktree is unavailable`）で失敗する。
    pub fn retry_worktree_path(
        &self,
        node_execution_id: &NodeExecutionId,
        presence: NodeProcessPresence,
    ) -> Result<&str, WorkflowError> {
        if !self
            .node_execution(node_execution_id)
            .is_some_and(|node| self.can_retry_node(node, presence))
        {
            return Err(WorkflowError::invalid_state(
                "Only an unfinished Command without a process can be retried. A Session can be retried only before it starts.",
            ));
        }
        self.execution_worktree_path(node_execution_id)
            .ok_or_else(|| WorkflowError::invalid_state("execution worktree is unavailable"))
    }

    /// NodeExecution `node_execution_id` の、利用者による再実行を受け付けるかを決める。
    ///
    /// `presence` は、その NodeExecution の process の有無、`worktree_exists` は
    /// [`Self::retry_worktree_path`] が返した worktree が在るかである。
    /// `retry_worktree_path` が受け付けないときは、その失敗をそのまま返す。
    /// worktree が無い場合、自分の隔離 worktree を作り直せる Session だけを受け付ける。
    /// それ以外は WorkflowError::InvalidState（execution worktree does not exist）を返す。
    pub fn admit_retry(
        &self,
        node_execution_id: &NodeExecutionId,
        presence: NodeProcessPresence,
        worktree_exists: bool,
    ) -> Result<(), WorkflowError> {
        self.retry_worktree_path(node_execution_id, presence)?;
        if !worktree_exists && !self.recreates_worktree(node_execution_id) {
            return Err(WorkflowError::invalid_state(
                "execution worktree does not exist",
            ));
        }
        Ok(())
    }

    /// 会話が始まる前の異常終了で止まった NodeExecution `node_execution_id` を、サーバが起動し直すかと、
    /// 起動し直すまでの待機を決める。
    ///
    /// 起動し直すなら待機を返す。起動し直さないなら None を返す。見るのは、実行木の事実だけである。
    /// Session のプロセスが、会話が始まる前の異常終了で止まったことは、AgentSession が判定する
    /// （`AgentSession::observe_provider_process_exit`）。その判定を受け取ったかは、置き換えの操作
    /// （[`Self::restart_attempt`]）が確かめる。
    ///
    /// 起動し直すのは、進んでいる実行木の、Session を接続している、置き換えられる Session の NodeExecution
    /// である。進まない実行木（アーカイブされた実行木を含む）、NodeExecution が無いとき、Session の
    /// NodeExecution でないとき、Session を接続していないとき、完了したか新しい attempt に置き換えられた
    /// NodeExecution は、起動し直さない。
    /// process の起動か Session の引き継ぎの後で実行木がアーカイブされた NodeExecution も、起動し直さない。
    /// 実行木を復元した後も同じである。起動し直しを待っているあいだのアーカイブは、復元しても、起動し直しを取りやめる。
    ///
    /// 続けて起動し直した回数は、この NodeExecution に記録された回数（`AbnormalExitRestartCounted`）である。
    /// 次の起動し直しが何回目になるかと、上限に達したかは `AbnormalExitRestartCount::next_after` が、
    /// 待機は `AbnormalExitRestartCount::wait_before` が決める。上限に達していたら、起動し直さない。
    pub fn abnormal_exit_restart_wait(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Option<std::time::Duration> {
        self.next_abnormal_exit_restart(node_execution_id)
            .map(AbnormalExitRestartCount::wait_before)
    }

    fn next_abnormal_exit_restart(&self, id: &NodeExecutionId) -> Option<AbnormalExitRestartCount> {
        let (node, _) = self.resumable_session(id).ok()?;
        if !self.is_active() || !node.can_restart() || self.replayed.archived_after_start(id) {
            return None;
        }
        AbnormalExitRestartCount::next_after(self.replayed.abnormal_exit_restarts(id))
    }

    /// 利用者の再実行か、会話を再開できない Session の作り直しか、会話が始まる前の異常終了で止まった
    /// Session の起動し直しで、NodeExecution `node_execution_id` を新しい attempt `new_node_execution_id` に
    /// 置き換える。
    ///
    /// 最初に、置き換えてよいかを、理由 `grounds` が持つ観測で確かめる。利用者の再実行は
    /// [`Self::admit_retry`]、Session の作り直しは [`Self::session_resume_action`] が決める。
    /// 受け付けないときは、何も変えずに、その失敗を返す。Session の作り直しで、同じ会話を
    /// 使い続けられるときは、`WorkflowError::InvalidState`
    /// （`node execution '<ID>' can resume its conversation`）で失敗する。
    /// 置き換えてよいかを確かめずに置き換える入口は無い。
    ///
    /// 会話が始まる前の異常終了による起動し直し（`AbnormalExitBeforeConversation`）は、次の全部を
    /// 満たすときだけ受け付ける。
    ///
    /// - 判定 `exit` を下した AgentSession が、この NodeExecution が接続している Session である。
    ///   そうでなければ `WorkflowError::InvalidState`
    ///   （`node execution '<ID>' is not restarted after an abnormal exit`）で失敗する。
    /// - 起動し直す NodeExecution である（[`Self::abnormal_exit_restart_wait`] が待機を返す）。
    ///   そうでなければ、同じ文言の `WorkflowError::InvalidState` で失敗する。待機のあいだに
    ///   実行木がアーカイブされたときと、利用者の操作で新しい attempt に置き換えられたときが、これに当たる。
    /// - 利用者が Terminal を開いたときに、新しい attempt に置き換える NodeExecution である
    ///   （[`Self::session_resume_action`] が `RestartAttempt` を返す）。同じ会話を使い続けられるときと、
    ///   `session_resume_action` が失敗するときは、Session の作り直しと同じ失敗を返す。会話 ID が紐付いた
    ///   Session、プロセスが居るか分からない Session、親や実行木から借りた worktree を失った Session が、
    ///   これに当たる。
    ///
    /// 新しい attempt は、前の会話を引き継がない。会話を引き継ぐ呼び出し（`SessionLifetime::Scoped`、
    /// `SessionLifetime::Singleton`）の Session でも、新しい会話で始まる
    /// （`ConversationInheritanceRequest::StartFresh`）。
    ///
    /// 返す事実は、再実行の指示（`RetryRequested`）、新しい attempt の開始の順に並ぶ。
    /// 会話が始まる前の異常終了による起動し直しでは、最後に、新しい attempt の NodeExecution に、続けて
    /// 起動し直した回数の事実（`AbnormalExitRestartCounted`）を足す。値は、置き換えた NodeExecution の
    /// 回数の次の回数（`AbnormalExitRestartCount::next_after`）である。ほかの理由では、回数の事実を
    /// 足さない。利用者の操作でできた attempt は、数え直しになる。
    ///
    /// 置き換えられない NodeExecution は `WorkflowError::InvalidState`
    /// （`node execution '<ID>' is not retryable`）で失敗する。事実を作れないときは
    /// `restart_node_attempt_at` と `node_fact` の失敗をそのまま返す。
    pub fn restart_attempt(
        &mut self,
        node_execution_id: &NodeExecutionId,
        grounds: AttemptRestartGrounds,
        new_node_execution_id: NodeExecutionId,
        timestamp: f64,
    ) -> Result<RestartedNodeAttempt, WorkflowError> {
        let mut count = None;
        match grounds {
            AttemptRestartGrounds::UserRetry {
                presence,
                worktree_exists,
            } => self.admit_retry(node_execution_id, presence, worktree_exists)?,
            AttemptRestartGrounds::UnresumableSession {
                presence,
                continuity,
            } => self.require_session_restart(node_execution_id, presence, continuity)?,
            AttemptRestartGrounds::AbnormalExitBeforeConversation {
                exit,
                presence,
                continuity,
            } => {
                count = Some(self.next_abnormal_exit_restart(node_execution_id)
                    .filter(|_| self.connected_session(node_execution_id) == Some(exit.agent_session_id()))
                    .ok_or_else(|| WorkflowError::invalid_state(format!(
                        "node execution '{node_execution_id}' is not restarted after an abnormal exit"
                    )))?);
                self.require_session_restart(node_execution_id, presence, continuity)?;
            }
        }
        let mut restarted = self
            .restart_node_attempt_at(
                node_execution_id,
                new_node_execution_id,
                crate::domain::workflow::value_objects::ConversationInheritanceRequest::StartFresh,
                timestamp,
            )?
            .ok_or_else(|| {
                WorkflowError::invalid_state(format!(
                    "node execution '{node_execution_id}' is not retryable"
                ))
            })?;
        self.append_restart_count(&mut restarted, count, timestamp)?;
        Ok(restarted)
    }

    fn require_session_restart(
        &self,
        id: &NodeExecutionId,
        presence: NodeProcessPresence,
        continuity: ConversationContinuity,
    ) -> Result<(), WorkflowError> {
        match self.session_resume_action(id, presence, continuity)? {
            SessionResumeAction::RestartAttempt => Ok(()),
            SessionResumeAction::ResumeConversation { .. } => Err(WorkflowError::invalid_state(
                format!("node execution '{id}' can resume its conversation"),
            )),
        }
    }

    fn append_restart_count(
        &self,
        restarted: &mut RestartedNodeAttempt,
        count: Option<AbnormalExitRestartCount>,
        timestamp: f64,
    ) -> Result<(), WorkflowError> {
        if let Some(count) = count {
            restarted.facts.push(self.node_fact(
                restarted.leaf.node_execution_id(),
                NodeFact::AbnormalExitRestartCounted(count),
                timestamp,
            )?);
        }
        Ok(())
    }

    /// NodeExecution `node_execution_id` への Submit と、成果 `output` を受け付ける。
    ///
    /// Submit の合図を受け付けず、成果も無いときは None を返す。成果があれば成果の事実を足す。
    /// Submit の合図を受け付けたときは、続けて完了の握手をする。
    /// 提出先の表示名 `node_name`、attempt、Session は成果の事実に使う。
    /// 成果が提出先の NodeExecution の定義とは別の定義で検証されたものなら、何も変えずに
    /// `WorkflowError::InvalidState`（`submitted output was validated for node definition '<成果の定義の ID>',
    /// but node execution '<node_execution_id>' runs node definition '<提出先の定義の ID>'`）で失敗する。
    /// ほかの失敗は `record_node_submit`、`apply_submitted_output`、`apply_node_completion_handshake` の
    /// 失敗をそのまま返す。
    #[allow(clippy::too_many_arguments)]
    pub fn accept_submission(
        &mut self,
        node_execution_id: &NodeExecutionId,
        node_name: String,
        attempt: u32,
        session_id: Option<String>,
        output: Option<SubmittedOutput>,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> NodeDefinitionId,
        timestamp: f64,
    ) -> Result<Option<AppliedSubmission>, WorkflowError> {
        if let (Some(output), Some(node)) = (&output, self.node_execution(node_execution_id)) {
            if output.definition_id != node.definition_id {
                return Err(WorkflowError::invalid_state(format!(
                    "submitted output was validated for node definition '{}', but node execution '{node_execution_id}' runs node definition '{}'",
                    output.definition_id, node.definition_id
                )));
            }
        }
        let submit_fact = self.record_node_submit(node_execution_id, timestamp)?;
        let submit_signal_applied = submit_fact.is_some();
        if !submit_signal_applied && output.is_none() {
            return Ok(None);
        }
        let mut facts = Vec::from_iter(submit_fact);
        if let Some(output) = output {
            facts.push(self.apply_submitted_output(
                node_name,
                node_execution_id,
                attempt,
                session_id,
                output.contract,
                output.artifact,
                output.result,
                timestamp,
            )?);
        }
        let advance = if submit_signal_applied {
            let applied = self.apply_node_completion_handshake(
                node_execution_id,
                new_id,
                new_definition_id,
                timestamp,
            )?;
            facts.extend(applied.facts);
            applied.advance
        } else {
            None
        };
        Ok(Some(AppliedSubmission { facts, advance }))
    }

    /// Command の NodeExecution `node_execution_id` の process を今起動してよいかを決める。
    ///
    /// `presence` は、その NodeExecution の process の有無である。
    /// Node の process を起動できる状態で、process がまだ動いていないときだけ起動してよい。
    pub fn admits_command_start(
        &self,
        node_execution_id: &NodeExecutionId,
        presence: NodeProcessPresence,
    ) -> bool {
        self.can_start_node_process(node_execution_id) && presence != NodeProcessPresence::Live
    }

    /// 葉 `leaf` を今起動してよいかを決め、Command として起動する内容か、Session として起動する候補を返す。
    ///
    /// Node の定義は、実行木が持つ workflow 定義から、NodeExecution が持つ定義の ID で引く。
    /// PromptFile の中身は使わない。PromptFile が要るのは、新しい Session に最初に渡す指示を作るとき
    /// （`StartedPrompts::session_leaf_launch`）だけである。
    /// `Err` は、まとめて起動する葉すべての起動を中断する失敗である。
    /// [`LeafLaunch::FailNode`] は、この葉だけを Node の失敗として記録し、ほかの葉の起動は続ける結果である。
    ///
    /// 実行木が workflow 定義を持たない（終わった実行木）ときと、NodeExecution が無いときは、
    /// 起動できる状態でないので None を返す。
    /// 定義に無い Node は [`LeafLaunchRejection::Undefined`] で失敗する。
    /// Node の process を起動できる状態でなければ None を返す。
    /// 起動できる状態で worktree の path を決められないときは [`LeafLaunchRejection::WorktreeUnavailable`]、
    /// Command の葉の定義が Command でないときは [`LeafLaunchRejection::NotCommand`] で失敗する。
    /// Command の attempt は NodeExecution の attempt である。
    /// Command の定義の `env` を束縛で解決できないときは、`WorkflowError::Validation`
    /// （`failed to prepare command environment: <理由>`）を持つ [`LeafLaunch::FailNode`] を返す。
    ///
    /// Session の葉は、引き継いだ相手（[`Self::inheritance_source`]）が無ければ、新しい Session を
    /// 起動する候補（[`LeafLaunch::Session`]）を返す。相手があれば、観測する相手を持つ
    /// [`LeafLaunch::InheritedSession`] を返す。起動する内容は、[`Self::inherited_session_start`] が決める。
    /// 今回の呼び出しの指示を待っている NodeExecution（[`Self::awaits_call_instruction`]）は、
    /// Node の process を起動できる状態として扱う。
    pub fn leaf_launch(&self, leaf: &LeafStart) -> Result<Option<LeafLaunch>, LeafLaunchRejection> {
        let Some(workflow) = self.runtime.workflow.as_ref() else {
            return Ok(None);
        };
        let Some(execution) = self.node_execution(&leaf.node_execution_id) else {
            return Ok(None);
        };
        let node = workflow.node(&execution.definition_id).ok_or_else(|| {
            LeafLaunchRejection::Undefined {
                node_name: leaf.node_name.clone(),
            }
        })?;
        if !self.can_start_node_process(&leaf.node_execution_id)
            && !self.awaits_call_instruction(&leaf.node_execution_id)
        {
            return Ok(None);
        }
        let worktree_path = self
            .execution_worktree_path(&leaf.node_execution_id)
            .map(str::to_string)
            .ok_or(LeafLaunchRejection::WorktreeUnavailable)?;
        Ok(Some(match leaf.kind {
            LeafKind::Command => {
                let command =
                    node.command_spec()
                        .ok_or_else(|| LeafLaunchRejection::NotCommand {
                            node_name: leaf.node_name.clone(),
                        })?;
                match reference::resolve_command_environment(&command.env, &leaf.bindings) {
                    Ok(definition_env) => LeafLaunch::Command {
                        worktree_path,
                        command: command.run.clone(),
                        definition_env,
                        attempt: execution.attempt,
                        contract: node.artifact().map(str::to_owned),
                    },
                    Err(error) => LeafLaunch::FailNode(WorkflowError::validation(format!(
                        "failed to prepare command environment: {error}"
                    ))),
                }
            }
            LeafKind::Session => {
                if let Some((source, session_id)) = self
                    .inheritance_source(&leaf.node_execution_id)
                    .and_then(|source| Some((&source.id, self.connected_session(&source.id)?)))
                {
                    LeafLaunch::InheritedSession(InheritedSessionCandidate {
                        leaf: leaf.clone(),
                        source: source.clone(),
                        session_id: session_id.to_owned(),
                        worktree_path,
                    })
                } else {
                    LeafLaunch::Session(SessionLeafCandidate {
                        leaf: leaf.clone(),
                        worktree_path,
                    })
                }
            }
        }))
    }

    /// 引き継ぐ相手がある葉 `candidate` について、相手の Session を続けて使うと今決められるかを、
    /// 相手のプロセスが居るかと、相手と今回の呼び出しの作業場所から決める。
    ///
    /// `presence` は、相手（[`InheritedSessionCandidate::source`]）のプロセスが居るかである。
    /// 次の順に決める。
    /// 1. 相手の Session を接続済みの NodeExecution（[`Self::awaits_call_instruction`]）は、`presence` に
    ///    関わらず、続けて使う（[`InheritedSessionStart::Decided`] に [`InheritedSessionLaunch::Continue`] を
    ///    入れて返す）。その Session を同じ会話で起こせなければ、起動の失敗になり、NodeExecution は進まずに
    ///    残る。一時的な失敗は、起動の再試行（[`Self::restart_for_startup_retry`]）が、NodeExecution を新しい
    ///    attempt に置き換えてやり直す。新しい attempt は Session を接続していないので、ここから決め直す。
    ///    それ以外の失敗は、利用者が Terminal を開いたときに [`Self::session_resume_action`] が、新しい
    ///    attempt に置き換えるかを決める。
    /// 2. プロセスが居ないと確かめられた（`ConfirmedAbsent`）ときは、[`InheritedSessionStart::Absent`] を返す。
    ///    起動する内容は、会話と作業場所を観測してから、[`Self::absent_inherited_session_launch`] が決める。
    ///    会話と作業場所は、このときにだけ観測する。
    /// 3. プロセスが居ないと確かめられていないときは、相手の作業場所と、今回の呼び出しの作業場所
    ///    （どちらも [`Self::execution_worktree_path`]）を比べる。同じなら、相手の Session を続けて使う
    ///    （`Continue`）。居るプロセスに、今回の指示が届く。プロセスが居れば、会話が記録される前でも
    ///    続けて使う。違うなら、[`InheritedSessionStart::Displaced`] を返す。居るプロセスは相手の
    ///    作業場所で動いているので、止めてから、今回の呼び出しの作業場所で同じ会話のプロセスを起こす。
    ///    相手の作業場所を決められないときも、同じ作業場所だと確かめられないので、`Displaced` を返す。
    ///    止めた後の葉は、止めた後に読み直した値から [`DisplacedInheritedSession::stopped`] が作る。
    ///
    /// 続けて使う Session に渡す指示は [`prompt_composition::session_continuation_instruction`] が作る。
    /// PromptFile の中身は使わない。定義に無い Node は [`LeafLaunchRejection::Undefined`] で失敗する。
    pub fn inherited_session_start(
        &self,
        candidate: InheritedSessionCandidate,
        presence: NodeProcessPresence,
    ) -> Result<InheritedSessionStart, LeafLaunchRejection> {
        if !self.awaits_call_instruction(&candidate.leaf.node_execution_id) {
            if presence == NodeProcessPresence::ConfirmedAbsent {
                return Ok(InheritedSessionStart::Absent(AbsentInheritedSession(
                    candidate,
                )));
            }
            if self.execution_worktree_path(&candidate.source)
                != Some(candidate.worktree_path.as_str())
            {
                return Ok(InheritedSessionStart::Displaced(DisplacedInheritedSession(
                    candidate,
                )));
            }
        }
        self.inherited_continuation(candidate)
            .map(InheritedSessionLaunch::Continue)
            .map(InheritedSessionStart::Decided)
    }

    /// 相手のプロセスが居ない葉 `candidate` を起動する内容を、会話を使い続けられるか（`continuity`）から決める。
    ///
    /// `continuity` は、Session（[`AbsentInheritedSession::session_id`]）に再開できる会話が残っているかと、
    /// 今回の呼び出しの作業場所（[`AbsentInheritedSession::worktree_path`]）が在るかを観測した値から
    /// [`ConversationContinuity::observed`] が決めた値である。使い続けられるかは、ここでは決め直さない。
    /// 相手が使った worktree が在るかは、`continuity` に入らない。相手が使った worktree が失われていても、
    /// 今回の呼び出しの作業場所が在れば、会話を引き継いで進む。
    /// 作業場所が無いときは、再開できる会話が残っているかに関わらず、プロセスを起こさない
    /// （[`InheritedSessionLaunch::WorktreeUnavailable`]）。無い作業場所では、会話を続けることも、新しい Session を
    /// 起動することもできない。起こせないと分かっている起動を要求せず、起動の失敗は
    /// [`LeafLaunchRejection::WorktreeUnavailable`] である。業務の失敗なので、
    /// 起動の再試行の対象にならない。相手の Session は接続する。接続しておけば、起動に失敗した
    /// NodeExecution が Session を持つので、利用者がその Terminal を開いたときに
    /// [`Self::session_resume_action`] が、新しい attempt に置き換えるかを決められる。
    /// 作業場所が在るときは、再開できる会話が残っていれば、相手の Session を続けて使う
    /// （[`InheritedSessionLaunch::Continue`]）。残っていなければ、新しい Session を起動する候補を返す
    /// （[`InheritedSessionLaunch::StartSession`]）。
    /// 後を継いだ NodeExecution は、会話を続けるときも、新しい Session を起動するときも、
    /// 今回の呼び出しの作業場所で動く（`ConversationInheritance::Successor`）。
    /// 続けて使う Session に渡す指示は [`prompt_composition::session_continuation_instruction`] が作る。
    /// PromptFile の中身は使わない。定義に無い Node は [`LeafLaunchRejection::Undefined`] で失敗する。
    pub fn absent_inherited_session_launch(
        &self,
        candidate: AbsentInheritedSession,
        continuity: ConversationContinuity,
    ) -> Result<InheritedSessionLaunch, LeafLaunchRejection> {
        let candidate = candidate.0;
        match continuity {
            ConversationContinuity::WorktreeMissing => Ok(
                InheritedSessionLaunch::WorktreeUnavailable(SessionWorkplaceUnavailable {
                    node_execution_id: candidate.leaf.node_execution_id,
                }),
            ),
            ConversationContinuity::ConversationLost => {
                Ok(InheritedSessionLaunch::StartSession(SessionLeafCandidate {
                    leaf: candidate.leaf,
                    worktree_path: candidate.worktree_path,
                }))
            }
            ConversationContinuity::Resumable => self
                .inherited_continuation(candidate)
                .map(InheritedSessionLaunch::Continue),
        }
    }

    fn inherited_continuation(
        &self,
        candidate: InheritedSessionCandidate,
    ) -> Result<SessionContinuation, LeafLaunchRejection> {
        let leaf = &candidate.leaf;
        let undefined = || LeafLaunchRejection::Undefined {
            node_name: leaf.node_name.clone(),
        };
        let workflow = self.runtime.workflow.as_ref().ok_or_else(undefined)?;
        let node = self
            .node_execution(&leaf.node_execution_id)
            .and_then(|execution| workflow.node(&execution.definition_id))
            .ok_or_else(undefined)?;
        let instruction = prompt_composition::session_continuation_instruction(
            node,
            &leaf.node_execution_id,
            &leaf.bindings,
            workflow.schemas(),
        );
        Ok(SessionContinuation {
            session_id: candidate.session_id,
            node_execution_id: candidate.leaf.node_execution_id,
            instruction,
        })
    }

    /// NodeExecution `node_execution_id` が、引き継ぐ Session を接続済みで、今回の呼び出しの指示を
    /// まだ受け付けていないかを返す。
    ///
    /// 引き継ぐ相手（[`Self::inheritance_source`]）の Session を接続していて、`Running` で、
    /// 今回の呼び出しの指示の受理（[`crate::domain::workflow::SessionContinuationAdmittedFact::admits_call`]）が
    /// 事実に無いときに true を返す。
    /// 完了シグナルは見ない。指示を受け付ける前に届いた Stop は、前の呼び出しの間に始まった応答の
    /// 終わりで、今回の指示を受け付けたことにはならない。接続を記録した後、指示を受け付ける前にサーバが止まった
    /// NodeExecution である。作業場所の準備、葉の起動、サーバの起動時の起動し直しは、
    /// どれもこの判断で、この NodeExecution を通す。
    pub fn awaits_call_instruction(&self, node_execution_id: &NodeExecutionId) -> bool {
        let Some(node) = self.node_execution(node_execution_id) else {
            return false;
        };
        let session_id = self.connected_session(node_execution_id);
        session_id.is_some()
            && self
                .inheritance_source(node_execution_id)
                .is_some_and(|source| self.connected_session(&source.id) == session_id)
            && node.status == RuntimeNodeExecutionStatus::Running
            && !self.replayed.call_admitted(node_execution_id)
    }

    /// 引き継ぐ相手（[`Self::inheritance_source`]）の Session を、NodeExecution `node_execution_id` の
    /// Session として接続し、記録する事実を返す。
    ///
    /// 引き継ぎを記録するときに通す。引き継ぎの事実（`SessionInherited`）の再生は、記録した接続を
    /// [`Self::replay_session_connection`] で反映し、この操作は通さない。
    ///
    /// 次の順に決める。
    /// 1. NodeExecution が、相手の Session をすでに接続しているときは、何も変えずに None を返す。
    ///    相手の条件より先に見る。接続を記録した後は、Session をいま使っている NodeExecution が
    ///    この NodeExecution に移っているので、同じ接続をもう一度求められても失敗にしない。
    ///    接続を記録した後、今回の指示を受け付ける前にサーバが止まった NodeExecution
    ///    （[`Self::awaits_call_instruction`]）を起動し直すときが、これに当たる。
    /// 2. 引き継ぐ相手が無いとき、相手が Session を持たないとき、Node の process を起動できる状態で
    ///    ないときは、何も変えずに失敗する。相手がこの NodeExecution と同じ定義の Session の NodeExecution で
    ///    ないとき、相手がその Session をいま使っている NodeExecution でないとき、NodeExecution が別の
    ///    Session を接続済みのときも失敗する。この 3 つは、接続が確かめる
    ///    （`SessionConnections::inherit`）。事実の再生も同じ関数を通るので、再生でも確かめる。失敗は、
    ///    何も変えずに `WorkflowError::InvalidState`
    ///    （`NodeExecution '<ID>' does not admit AgentSession attachment`）で失敗する。
    ///    前の NodeExecution は、引き継がれた後も Session の ID を持ち続けるので、いま使っていない
    ///    相手からは引き継がない。
    /// 3. 受け付けたら、相手の Session を NodeExecution に持たせ、その Session をいま使っている
    ///    NodeExecution を、この NodeExecution に変えて、引き継ぎの事実（`SessionInherited`）を返す。
    ///    接続する Session は、実行木が相手から引く。事実には、Session の ID と相手を記録する。
    ///    プロセスの起動としては数えない。
    pub fn attach_inherited_session(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> Result<Option<PendingNodeFact>, WorkflowError> {
        let invalid = || {
            WorkflowError::invalid_state(format!(
                "NodeExecution '{}' does not admit AgentSession attachment",
                node_execution_id.as_str()
            ))
        };
        let source = self
            .inheritance_source(node_execution_id)
            .ok_or_else(invalid)?;
        let session_id = self.connected_session(&source.id).ok_or_else(invalid)?;
        if self.node_execution(node_execution_id).is_none() {
            return Err(invalid());
        }
        if self.connected_session(node_execution_id) == Some(session_id) {
            return Ok(None);
        }
        if !self.can_start_node_process(node_execution_id) {
            return Err(invalid());
        }
        let session_id = session_id.to_owned();
        let source_id = source.id.clone();
        let fact = self.node_fact(
            node_execution_id,
            NodeFact::SessionInherited(crate::domain::workflow::SessionInheritedFact {
                session_id: session_id.clone(),
                source: source_id.clone(),
            }),
            timestamp,
        )?;
        let nodes = &self.runtime.node_executions;
        let inherited =
            self.session_connections
                .inherit(node_execution_id, &session_id, &source_id, |id| {
                    Self::started_session(nodes, id)
                });
        if inherited != Ok(true) {
            return Err(invalid());
        }
        self.runtime.updated_at = timestamp;
        Ok(Some(fact))
    }

    /// 用意した Session `prepared` を、その宛先の NodeExecution の Session として接続し、記録する事実を返す。
    ///
    /// 接続先は `prepared` が持つ NodeExecution である。呼び出し元は、別の NodeExecution を指定できない。
    /// `prepared` の宛先が、この実行木でないときは `WorkflowError::InvalidState`
    /// （`AgentSession was prepared for another execution tree`）で失敗する。
    /// 接続を受け付けるかは [`Self::attach_node_session`] だけが決める。受け付けないときは `WorkflowError::InvalidState`
    /// （`NodeExecution '<ID>' does not admit AgentSession attachment`）で失敗する。
    /// 接続の事実を作れないときは、その失敗の文言を持つ `WorkflowError::InvalidState` で失敗する。
    pub fn attach_prepared_session(
        &mut self,
        prepared: &crate::domain::workflow::PreparedNodeSession,
        timestamp: f64,
    ) -> Result<PendingNodeFact, WorkflowError> {
        if prepared.execution_tree_id().as_str() != self.id {
            return Err(WorkflowError::invalid_state(
                "AgentSession was prepared for another execution tree",
            ));
        }
        let node_execution_id = prepared.node_execution_id();
        let attached = self
            .attach_node_session(
                node_execution_id,
                prepared.session_id().to_owned(),
                timestamp,
            )
            .map_err(|error| WorkflowError::InvalidState(error.to_string()))?;
        attached.ok_or_else(|| {
            WorkflowError::InvalidState(format!(
                "NodeExecution '{node_execution_id}' does not admit AgentSession attachment"
            ))
        })
    }

    /// NodeExecution `node_execution_id` を起動する前に、その worktree をどう用意するかを決める。
    ///
    /// worktree を用意できる状態でない NodeExecution は `Skip` にする。
    /// 専用の worktree（`ConversationInheritance::own_worktree`）を持つ NodeExecution だけを `Isolated` にする。
    /// 会話の後を継ぐ NodeExecution も、専用の worktree を持てば `Isolated` にする。
    /// 専用の worktree を持たない NodeExecution は `Inherited` にする。
    /// 作る worktree を持つのに親の worktree の path を決められないときは `WorkflowError::InvalidState`
    /// （`parent execution worktree is unavailable`）で失敗する。
    pub fn worktree_preparation(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<NodeWorktreePreparation, WorkflowError> {
        let Some(node) = self
            .node_execution(node_execution_id)
            .filter(|node| self.can_prepare_node_worktree(&node.id))
        else {
            return Ok(NodeWorktreePreparation::Skip);
        };
        let Some(worktree) = node.inheritance.own_worktree().cloned() else {
            return Ok(NodeWorktreePreparation::Inherited);
        };
        let parent_worktree_path = self
            .parent_worktree_path(&node.id)
            .map(str::to_string)
            .ok_or_else(|| {
                WorkflowError::invalid_state("parent execution worktree is unavailable")
            })?;
        Ok(NodeWorktreePreparation::Isolated {
            worktree,
            parent_worktree_path,
        })
    }

    /// 専用の worktree を用意した合成子 `scope_id` の子の実行を始める。
    ///
    /// 合成子が worktree を用意できる状態でなければ None を返す。子の実行を始められないときは、
    /// `start_prepared_composite` の失敗の文言を持つ `WorkflowError::InvalidState` で失敗する。
    pub fn start_prepared_composite_if_preparable(
        &mut self,
        scope_id: &NodeExecutionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> NodeDefinitionId,
        timestamp: f64,
    ) -> Result<Option<AppliedAdvance>, WorkflowError> {
        if !self.can_prepare_node_worktree(scope_id) {
            return Ok(None);
        }
        self.start_prepared_composite(scope_id, new_id, new_definition_id, timestamp)
            .map(Some)
            .map_err(|error| WorkflowError::InvalidState(error.to_string()))
    }

    /// Session `session_id` の NodeExecution `node_execution_id` の会話を、今再開してよいかを、実行木の
    /// 状態だけから確かめる。
    ///
    /// 確かめるのは、NodeExecution が、会話の再開を受け付けられる NodeExecution
    /// （[`Self::resumable_session`]）のままであることと、接続している Session が `session_id` であること
    /// である。受け付ける規則は、[`Self::session_resume_action`] と同じ 1 つを通す。
    /// 観測した値は受け取らない。会話を使い続けられるかは、呼び出し元が先に
    /// [`Self::session_resume_action`] で、観測した値から決めている。
    /// プロセスが居るかと、会話が残っているかは、プロセスを起こす直前に AgentSession が確かめ直す
    /// （`AgentSession::workflow_process_action`、`AgentSession::authorize_resume`）。
    /// NodeExecution が無ければ `WorkflowError::InvalidState`（`Session attempt no longer exists`）、
    /// Session の NodeExecution でないとき、接続している Session が `session_id` でないときは
    /// `WorkflowError::InvalidState`（`Session attempt cannot be resumed`）で失敗する。
    pub fn admit_session_resume(
        &self,
        node_execution_id: &NodeExecutionId,
        session_id: &str,
    ) -> Result<(), WorkflowError> {
        let cannot_resume = || WorkflowError::invalid_state("Session attempt cannot be resumed");
        let (_, connected) = self
            .resumable_session(node_execution_id)
            .map_err(|rejection| match rejection {
                SessionResumeRejection::NodeExecutionNotFound => {
                    WorkflowError::invalid_state("Session attempt no longer exists")
                }
                _ => cannot_resume(),
            })?;
        if connected != session_id {
            return Err(cannot_resume());
        }
        Ok(())
    }

    /// 起動の再試行で、同じ attempt の NodeExecution `node_execution_id` をどう起動し直すかを決める。
    ///
    /// 進まない実行木では None を返す。専用の worktree を持つ合成子は子の起動の準備から、
    /// 葉は今のスコープの状態で解決し直した束縛で起動し直す。
    /// 葉の起動を作れないときは、`leaf_start_for` の失敗をそのまま返す。
    pub fn startup_retry_start(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<NodeStart>, WorkflowError> {
        if !self.is_active() {
            return Ok(None);
        }
        if let Some(composite) = self.isolated_composite_start(node_execution_id) {
            return Ok(Some(NodeStart::PrepareComposite(composite)));
        }
        self.leaf_start_for(node_execution_id)
            .map(|leaf| Some(NodeStart::Leaf(leaf)))
    }

    /// 起動の再試行で、process の有無を確かめる NodeExecution `node_execution_id` を返す。
    ///
    /// 進まない実行木、専用の worktree を持つ合成子、NodeExecution が無いときは、process の有無を
    /// 使わないので None を返す。
    pub fn startup_retry_process_target(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Option<&RuntimeNodeExecution> {
        if !self.is_active() || self.isolated_composite_start(node_execution_id).is_some() {
            return None;
        }
        self.node_execution(node_execution_id)
    }

    /// 起動の再試行で、NodeExecution `node_execution_id` を新しい attempt に置き換えて起動し直すかを決める。
    ///
    /// 進まない実行木、NodeExecution が無いとき、process が無いと確かめられないときは起動し直さない。
    /// 専用の worktree を持つ合成子は、子の起動の準備からやり直す。`presence` は、その NodeExecution の
    /// process の有無を観測した値である。再実行の事実を作れないときは、その失敗の文言を持つ
    /// `WorkflowError::InvalidState` で失敗する。
    /// 同じ呼び出しのやり直しなので、置き換えられる NodeExecution が始めた会話があれば、
    /// 新しい attempt はそれを引き継ぐ（`ConversationInheritanceRequest::Inherit`）。
    /// 会話が始まる前の異常終了で続けて起動し直した回数も引き継ぐ。置き換えられる NodeExecution に
    /// 回数が記録されていれば、記録する事実の最後に、新しい attempt の NodeExecution の、同じ回数の事実
    /// （`AbnormalExitRestartCounted`）を足す。起動の再試行は、回数を増やさず、数え直しにもしない。
    pub fn restart_for_startup_retry(
        &mut self,
        node_execution_id: &NodeExecutionId,
        presence: NodeProcessPresence,
        new_node_execution_id: &mut dyn FnMut() -> NodeExecutionId,
        timestamp: f64,
    ) -> Result<StartupRetryRestart, WorkflowError> {
        if !self.is_active() {
            return Ok(StartupRetryRestart::NotRestarted);
        }
        if let Some(composite) = self.isolated_composite_start(node_execution_id) {
            return Ok(StartupRetryRestart::PrepareComposite(composite));
        }
        if self.node_execution(node_execution_id).is_none()
            || presence != NodeProcessPresence::ConfirmedAbsent
        {
            return Ok(StartupRetryRestart::NotRestarted);
        }
        Ok(
            match self
                .restart_node_attempt_at(
                    node_execution_id,
                    new_node_execution_id(),
                    crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
                    timestamp,
                )
                .map_err(|error| WorkflowError::InvalidState(error.to_string()))?
            {
                Some(mut restarted) => {
                    self.append_restart_count(
                        &mut restarted,
                        self.replayed.abnormal_exit_restarts(node_execution_id),
                        timestamp,
                    )?;
                    StartupRetryRestart::Restarted(restarted)
                }
                None => StartupRetryRestart::NotRestarted,
            },
        )
    }

    /// Command の NodeExecution `node_execution_id` の実行が、理由 `reason` で失敗したことの事実を作る。
    ///
    /// 失敗の種類は `NodeExecutionFailureKind::InfrastructureCrash` である。実行木の状態は変えない。
    /// 事実を作れないときは `node_fact` の失敗をそのまま返す。
    pub fn command_runtime_failure_fact(
        &self,
        node_execution_id: &NodeExecutionId,
        reason: String,
        timestamp: f64,
    ) -> Result<PendingNodeFact, WorkflowError> {
        self.node_fact(
            node_execution_id,
            NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                reason,
                failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
            }),
            timestamp,
        )
    }

    /// 次に適用する前進を決める。
    ///
    /// この実行木から導いた前進のうち、起動を決めた `starts` のどれかと同じ ID を進めるものを除く。
    /// 進まない実行木では、前進しない。空なら、前進は終わりである。
    pub fn advances_to_apply(&self, starts: &[NodeStart]) -> Vec<PendingAdvance> {
        if !self.is_active() {
            return Vec::new();
        }
        self.derive_pending_advances()
            .into_iter()
            .filter(|advance| {
                let scope_id = advance.scope_id();
                !starts
                    .iter()
                    .any(|start| start.node_execution_id() == scope_id)
            })
            .collect()
    }

    /// サーバの起動時の続きで、途切れた前進 `advance` を 1 つ進める。
    ///
    /// 前進が進めるのが専用の worktree を持つ合成子なら、前進を適用せず子の起動の準備に回す。
    /// それ以外は前進を適用する。適用できないときは `apply_pending_advance` の失敗をそのまま返す。
    pub fn apply_reconciliation_advance(
        &mut self,
        advance: &PendingAdvance,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> NodeDefinitionId,
        timestamp: f64,
    ) -> Result<ReconciliationStep, WorkflowError> {
        if let Some(start) = self.isolated_composite_start(advance.scope_id()) {
            return Ok(ReconciliationStep::PrepareComposite(start));
        }
        self.apply_pending_advance(advance, new_id, new_definition_id, timestamp)
            .map(ReconciliationStep::Applied)
    }
}

#[cfg(test)]
#[path = "progress_test.rs"]
mod progress_tests;
