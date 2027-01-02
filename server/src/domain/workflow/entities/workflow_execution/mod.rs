//! Workflow execution lifecycle aggregate.
//!
//! This aggregate is the single authority for execution lifecycle admission and
//! transitions. Runtime orchestration and event replay both call these methods;
//! neither is allowed to assign lifecycle state directly.
//!
//! 実行状態は実行木で表す: NodeExecution が親参照（`ExecutionParentRef`）で
//! 再帰木を成し、合成子（sequence / fanout）の実行インスタンスごとの進行
//! カーソル・子カウント・子 Artifact は `ScopeRuntime` が所有する。

pub mod scope;

mod artifact_replay;
mod progress;
pub use progress::{
    AbsentInheritedSession, AppliedSubmission, InheritedSessionCandidate, InheritedSessionLaunch,
    InheritedSessionStart, LeafLaunch, NodeWorktreePreparation, ReconciliationStep,
    SessionContinuation, StartupRetryRestart, SubmittedOutput,
};
mod replayed_facts;
mod start;
pub use start::{ExecutionTreeStart, StartedPrompts};
mod runtime_failure;
mod session_connections;
pub use session_connections::{
    NodeSessionUse, ReplayedFact, SessionConnectionError, SessionConnections, StartedSession,
};
mod started_workplace;
pub use started_workplace::StartedWorkplace;
mod terminal_replay;
pub(crate) mod worktree;

use std::collections::HashMap;

use crate::domain::agent_session::aggregates::AbnormalExitBeforeConversation;
use crate::domain::agent_session::ConversationContinuity;
use crate::domain::workflow::services::{
    reference as workflow_reference, transition as workflow_transition,
};
use crate::domain::workflow::value_objects::{
    ConversationInheritance, ConversationInheritanceRequest, ExecutionParentRef,
    ExecutionTreeLaunch, ItemDefinitionRecord, NodeCompletionSignal, NodeCompletionSignalState,
    NodeDefinitionId, NodeExecutionId, NodeHistoryEntry, NodeKindName, ResolvedNodeDefinition,
    ResolvedWorkflowDefinition, RuntimeArtifact, TokenUsage,
};
use crate::domain::workflow::{NodeFact, PendingNodeFact, RuntimeExecutionState, WorkflowValue};

pub use crate::domain::workflow::NodeExecutionStatus as RuntimeNodeExecutionStatus;

pub use scope::{FanoutScopeRuntime, ScopeRuntime, ScopeRuntimeKind, SequenceScopeRuntime};

#[derive(Debug, Clone, PartialEq)]
pub struct FanoutChildRuntime {
    pub node_execution_id: NodeExecutionId,
    /// この slot が実行する Node の定義。`items` のある Fanout では item ごとの定義である。
    pub definition_id: NodeDefinitionId,
    pub state: FanoutChildRuntimeState,
    pub result: Option<String>,
    pub artifact: Option<WorkflowValue>,
    pub contract: Option<String>,
    pub token_usage: TokenUsage,
    pub attempt: u32,
    pub completed_at: Option<f64>,
    /// この slot へ供給された items 要素（retry 時の再束縛に使う）。
    pub item: Option<WorkflowValue>,
}

impl FanoutChildRuntime {
    pub fn complete(
        &mut self,
        result: Option<String>,
        artifact: Option<WorkflowValue>,
        contract: Option<String>,
        token_usage: TokenUsage,
        completed_at: f64,
    ) -> TransitionOutcome {
        if self.state == FanoutChildRuntimeState::Completed {
            return TransitionOutcome::AlreadyApplied;
        }
        if self.state != FanoutChildRuntimeState::Running {
            return TransitionOutcome::NotApplicable;
        }
        self.state = FanoutChildRuntimeState::Completed;
        self.result = result;
        self.artifact = artifact;
        self.contract = contract;
        self.token_usage = token_usage;
        self.completed_at = Some(completed_at);
        TransitionOutcome::Applied
    }

    pub fn interrupt(&mut self, completed_at: f64) -> TransitionOutcome {
        if self.state == FanoutChildRuntimeState::Interrupted {
            return TransitionOutcome::AlreadyApplied;
        }
        if self.state != FanoutChildRuntimeState::Running {
            return TransitionOutcome::NotApplicable;
        }
        self.state = FanoutChildRuntimeState::Interrupted;
        self.completed_at = Some(completed_at);
        TransitionOutcome::Applied
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanoutChildRuntimeState {
    Running,
    Completed,
    Interrupted,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkflowDefaults;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewlyTerminalSession {
    pub node_execution_id: NodeExecutionId,
    pub agent_session_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalAttemptTarget {
    pub node_execution_id: NodeExecutionId,
    pub node_name: String,
    pub kind: NodeKindName,
    pub session_id: Option<String>,
    pub attempt: u32,
    pub parent: Option<ExecutionParentRef>,
    pub artifact: Option<WorkflowValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionResumeAction {
    /// 同じ会話でプロセスを起こす。値は、NodeExecution が接続している Session の ID である。
    ResumeConversation { session_id: String },
    /// 新しい attempt に置き換える。
    RestartAttempt,
}

/// NodeExecution を新しい attempt に置き換える理由と、置き換えてよいかを決めるための観測。
///
/// 置き換えの操作（[`ExecutionTree::restart_attempt`]）が受け取り、その操作の中で、置き換えてよいかを
/// 確かめる。観測は、その実行木を読んだ後に観測した値を渡す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttemptRestartGrounds {
    /// 利用者による再実行。置き換えてよいかは [`ExecutionTree::admit_retry`] が決める。
    UserRetry {
        presence: crate::domain::workflow::NodeProcessPresence,
        worktree_exists: bool,
    },
    /// 会話を再開できない Session の作り直し。置き換えてよいかは
    /// [`ExecutionTree::session_resume_action`] が決める。
    UnresumableSession {
        presence: crate::domain::workflow::NodeProcessPresence,
        continuity: ConversationContinuity,
    },
    /// 会話が始まる前の異常終了で止まった Session の、サーバによる起動し直し。置き換えてよいかは
    /// [`ExecutionTree::abnormal_exit_restart_wait`] と [`ExecutionTree::session_resume_action`] が決める。
    /// `exit` は、その Session の AgentSession が下した、会話が始まる前の異常終了の判定である。
    /// 判定を受け取らずに、この理由は作れない。
    /// 観測は、起動し直しの待機が終わった後に観測した値を渡す。
    AbnormalExitBeforeConversation {
        exit: AbnormalExitBeforeConversation,
        presence: crate::domain::workflow::NodeProcessPresence,
        continuity: ConversationContinuity,
    },
}

/// 利用者が Terminal を開いた、プロセスが居ない Session を、だれが起こすか。
/// [`ExecutionTree::session_resume_owner`] だけが決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionResumeOwner {
    /// 実行木が起こす。値は、Session をいま使っている NodeExecution である。同じ会話で起こすか、
    /// 新しい attempt に置き換えるかは、[`ExecutionTree::session_resume_action`] が決める。
    ExecutionTree(NodeExecutionId),
    /// 実行木は関わらない。同じ会話で起こせるかは、AgentSession だけが決める
    /// （`AgentSession::authorize_resume`）。
    AgentSession,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionResumeRejection {
    NodeExecutionNotFound,
    NotSession,
    /// NodeExecution が Session を接続していない。使い続ける会話も、失った会話も無い。
    SessionNotConnected,
    /// プロセスが居るか、居るかどうか分からないので、新しい attempt に置き換えられない。
    ProcessPresent,
    Unrecoverable,
}

impl std::fmt::Display for SessionResumeRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::NodeExecutionNotFound => "Node execution not found",
            Self::NotSession => "Only a Session Node can be resumed",
            Self::SessionNotConnected => "Node execution has no AgentSession connected",
            Self::ProcessPresent => "Session process is still running or its presence is unknown",
            Self::Unrecoverable => {
                "Session conversation or worktree is lost and the Node can no longer start a new attempt"
            }
        })
    }
}

impl From<SessionResumeRejection> for crate::domain::workflow::WorkflowError {
    fn from(rejection: SessionResumeRejection) -> Self {
        Self::SessionResumeRejected(rejection)
    }
}

/// One node attempt held inside the execution aggregate.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeNodeExecution {
    /// NodeExecution の、会話と worktree の始まり方。開始の事実に記録した値である。
    pub inheritance: ConversationInheritance,
    /// この呼び出しの置き場所が決める扱い。承認を待つか、新しい worktree で動くか、会話を引き継ぐ範囲である。
    ///
    /// NodeExecution を始めるときと、開始の事実を再生するときに、親の定義の要素から引いて持つ
    /// （`ExecutionTree::placement_under`）。事実には記録しない。始めた後は変わらない。
    /// 同じ定義の NodeExecution でも、親が違えば、値が違う。
    /// 本来の完了条件を満たした NodeExecution を承認待ちにするかは、この値の `approval` で決める。
    /// 定義を読めない実行木の再生で作った NodeExecution は、`CallPlacement::default()` を持つ。
    pub placement: crate::domain::workflow::CallPlacement,
    pub id: NodeExecutionId,
    pub execution_id: String,
    /// この NodeExecution が実行する Node の定義。
    pub definition_id: NodeDefinitionId,
    /// 定義の表示名。
    pub node_name: String,
    pub kind: NodeKindName,
    pub attempt: u32,
    pub status: RuntimeNodeExecutionStatus,
    /// この実行を置き換えた、新しい attempt の NodeExecution の ID。
    /// 置き換えられていなければ None。
    ///
    /// 置き換えられた実行の `status` は `Completed` である。
    /// 成果を出して完了した実行と区別するときは、この値を見る。
    pub superseded_by: Option<NodeExecutionId>,
    pub display_command: Option<String>,
    pub shell: Option<String>,
    pub cwd: Option<String>,
    pub artifact: Option<WorkflowValue>,
    /// 完了前に記録された結果 summary（親スコープを持たない root leaf でも
    /// 保持されるよう node 自身が持つ）。
    pub result_summary: Option<String>,
    pub token_usage: Option<TokenUsage>,
    pub parent: Option<ExecutionParentRef>,
    pub completion_signals: NodeCompletionSignalState,
    pub started_at: f64,
    pub completed_at: Option<f64>,
}

/// 新しい attempt の実行の ID から、それが置き換えた古い実行の ID への対応。
pub fn predecessors_by_successor(
    executions: &[RuntimeNodeExecution],
) -> HashMap<&NodeExecutionId, &NodeExecutionId> {
    executions
        .iter()
        .filter_map(RuntimeNodeExecution::replacement)
        .collect()
}

impl RuntimeNodeExecution {
    fn replacement(&self) -> Option<(&NodeExecutionId, &NodeExecutionId)> {
        Some((self.superseded_by.as_ref()?, &self.id))
    }

    /// 今も進む実行か。
    ///
    /// 完了した実行は進まない。新しい attempt に置き換えられた実行も、完了した実行である。
    /// 進まない実行は、提出、承認、完了のシグナル、Session の接続、Command の準備を受け付けない。
    pub fn is_active(&self) -> bool {
        self.status.is_active()
    }

    /// この実行を、新しい attempt `successor_id` に置き換えられた実行にする。
    ///
    /// 進む実行だけを置き換えられる。完了した実行と、既に置き換えられた実行には適用しない。
    /// `status` を `Completed` にし、完了の時刻を `timestamp` にする。
    pub fn supersede(
        &mut self,
        successor_id: &NodeExecutionId,
        timestamp: f64,
    ) -> TransitionOutcome {
        if !self.is_active() {
            return TransitionOutcome::NotApplicable;
        }
        self.superseded_by = Some(successor_id.clone());
        self.status = RuntimeNodeExecutionStatus::Completed;
        self.completed_at = Some(timestamp);
        TransitionOutcome::Applied
    }

    /// 成果を出して完了した実行か。新しい attempt に置き換えられた実行は含まない。
    pub fn completed_with_result(&self) -> bool {
        self.status
            .completed_with_result(self.superseded_by.as_ref())
    }

    /// Session を接続しているかは見ない。接続は実行木が持つので、実行木の
    /// `ExecutionTree::can_start_node_process` が確かめる。
    pub(super) fn can_start_process(&self) -> bool {
        self.is_active()
            && self.status == RuntimeNodeExecutionStatus::Running
            && !self.kind.is_composite_kind()
            && self.display_command.is_none()
    }

    pub fn is_fanout_child(&self) -> bool {
        self.parent
            .as_ref()
            .is_some_and(ExecutionParentRef::is_fanout_child)
    }

    /// 新しい attempt で再実行できるか。置き換えられた実行は再実行できない。
    pub fn can_restart(&self) -> bool {
        self.is_active() && self.status.can_restart(self.kind)
    }

    /// Retry できるか。置き換えられた実行は Retry できない。
    ///
    /// `session_connected` は、この NodeExecution が Session を接続しているかである。NodeExecution は
    /// 接続を持たないので、実行木が渡す（`ExecutionTree::can_retry_node`）。
    pub(super) fn can_retry(
        &self,
        presence: crate::domain::workflow::NodeProcessPresence,
        session_connected: bool,
    ) -> bool {
        self.is_active()
            && self
                .status
                .can_retry(self.kind, presence, session_connected)
    }

    pub(crate) fn command_preparation_transition(
        active: bool,
        previous: Option<(&str, Option<&str>, Option<&str>)>,
        next: (&str, Option<&str>, Option<&str>),
    ) -> TransitionOutcome {
        if previous == Some(next) {
            TransitionOutcome::AlreadyApplied
        } else if active {
            TransitionOutcome::Applied
        } else {
            TransitionOutcome::NotApplicable
        }
    }

    pub fn prepare_command(
        &mut self,
        display_command: String,
        shell: Option<String>,
        cwd: Option<String>,
    ) -> TransitionOutcome {
        let outcome = Self::command_preparation_transition(
            self.is_active(),
            self.display_command
                .as_deref()
                .map(|command| (command, self.shell.as_deref(), self.cwd.as_deref())),
            (&display_command, shell.as_deref(), cwd.as_deref()),
        );
        if outcome != TransitionOutcome::Applied {
            return outcome;
        }
        self.display_command = Some(display_command);
        self.shell = shell;
        self.cwd = cwd;
        TransitionOutcome::Applied
    }

    pub fn wait_for_approval(&mut self) -> TransitionOutcome {
        self.transition_status(RuntimeNodeExecutionStatus::WaitingApproval, None)
    }

    pub fn resume_after_approval(&mut self) -> TransitionOutcome {
        if self.status == RuntimeNodeExecutionStatus::Running {
            return TransitionOutcome::AlreadyApplied;
        }
        if self.status != RuntimeNodeExecutionStatus::WaitingApproval {
            return TransitionOutcome::NotApplicable;
        }
        self.status = RuntimeNodeExecutionStatus::Running;
        TransitionOutcome::Applied
    }

    /// 完了シグナル `signal` を受け付ける。
    ///
    /// 提出より前に届いた Stop を握手に数えるかは、この NodeExecution の始まり方が決める
    /// （`ConversationInheritance::stop_before_submit`）。会話を引き継ぐ呼び出しの NodeExecution は、
    /// 提出の後に届いた Stop でだけ握手が揃う。
    pub fn record_completion_signal(&mut self, signal: NodeCompletionSignal) -> TransitionOutcome {
        if self.kind != NodeKindName::Session || !self.is_active() {
            return TransitionOutcome::NotApplicable;
        }
        let next = self
            .completion_signals
            .receive(signal, self.inheritance.stop_before_submit());
        if next == self.completion_signals {
            return TransitionOutcome::AlreadyApplied;
        }
        self.completion_signals = next;
        TransitionOutcome::Applied
    }

    pub fn complete(
        &mut self,
        artifact: Option<WorkflowValue>,
        token_usage: Option<TokenUsage>,
        completed_at: f64,
    ) -> TransitionOutcome {
        if self.superseded_by.is_some() {
            return TransitionOutcome::NotApplicable;
        }
        if self.status == RuntimeNodeExecutionStatus::Completed {
            return TransitionOutcome::AlreadyApplied;
        }
        if !self.is_active() {
            return TransitionOutcome::NotApplicable;
        }
        if self.kind == NodeKindName::Session && !self.completion_signals.is_ready() {
            return TransitionOutcome::NotApplicable;
        }
        self.status = RuntimeNodeExecutionStatus::Completed;
        self.artifact = artifact;
        self.token_usage = token_usage;
        self.completed_at = Some(completed_at);
        TransitionOutcome::Applied
    }

    fn transition_status(
        &mut self,
        status: RuntimeNodeExecutionStatus,
        completed_at: Option<f64>,
    ) -> TransitionOutcome {
        if self.status == status {
            return TransitionOutcome::AlreadyApplied;
        }
        if !self.is_active() {
            return TransitionOutcome::NotApplicable;
        }
        self.status = status;
        self.completed_at = completed_at;
        TransitionOutcome::Applied
    }
}

/// 開始した直後の実行木を作る入力。
///
/// NodeExecution とスコープは持たない。開始の操作と事実の再生だけが、実行木に
/// NodeExecution とスコープを足す。
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionTreeRestore {
    pub id: String,
    pub workflow: ResolvedWorkflowDefinition,
    pub workflow_defaults: WorkflowDefaults,
    pub worktree_path: String,
    pub workspace_identity: String,
    pub repository_root: Option<String>,
    pub launched_as: ExecutionTreeLaunch,
    pub started_at: f64,
    pub updated_at: f64,
    pub request: Option<String>,
}

impl ExecutionTreeRestore {
    /// 定義 `workflow` に従う実行木を作る入力。
    pub fn started(id: String, workflow: ResolvedWorkflowDefinition) -> Self {
        Self {
            id,
            workflow,
            workflow_defaults: WorkflowDefaults,
            worktree_path: String::new(),
            workspace_identity: String::new(),
            repository_root: None,
            launched_as: ExecutionTreeLaunch::Workflow,
            started_at: 0.0,
            updated_at: 0.0,
            request: None,
        }
    }
}

/// A defined outcome for every operation/state matrix cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransitionOutcome {
    Applied,
    AlreadyApplied,
    NotApplicable,
    Rejected(TransitionRejection),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeCompletionHandshakeDecision {
    AwaitingSignal,
    CompleteAuto,
    RequestApproval,
    AlreadySettled,
    NotApplicable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppliedNodeCompletionHandshake {
    pub advance: Option<ExecutionAdvanceDecision>,
    /// 記録する事実（発生順）。
    pub facts: Vec<PendingNodeFact>,
    /// この握手で NodeExecution が完了したか。
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSubmitTarget {
    /// 提出先の NodeExecution が実行する Node の定義。
    pub definition_id: NodeDefinitionId,
    pub node_name: String,
    pub session_id: Option<String>,
    pub attempt: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestartedNodeAttempt {
    pub attempt: RuntimeNodeExecution,
    pub fanout_child: bool,
    /// 再起動対象の leaf 起動情報（束縛は再解決済み）。
    pub leaf: LeafStart,
    /// 記録する事実。再実行の指示（`RetryRequested`）、新しい attempt の開始の順に並ぶ。
    /// 新しい attempt が、会話が始まる前の異常終了で続けて起動し直した回数を持つときは、最後に、
    /// その回数の事実（`AbnormalExitRestartCounted`）が並ぶ。
    pub facts: Vec<PendingNodeFact>,
}

/// Command の実行結果を受け付けられなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOutputRejection {
    /// 定義が承認を求めているが、NodeExecution `node_execution_id` を承認待ちにできない。
    CannotWaitForApproval { node_execution_id: NodeExecutionId },
    /// 成果の事実の作成か、実行木の前進が失敗した。
    Workflow(crate::domain::workflow::WorkflowError),
}

impl std::fmt::Display for CommandOutputRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CannotWaitForApproval { node_execution_id } => write!(
                f,
                "command NodeExecution '{node_execution_id}' cannot wait for approval"
            ),
            Self::Workflow(error) => error.fmt(f),
        }
    }
}

impl From<CommandOutputRejection> for crate::domain::workflow::WorkflowError {
    /// 承認待ちにできないときは `InvalidState`、それ以外は元の失敗をそのまま返す。
    fn from(rejection: CommandOutputRejection) -> Self {
        match rejection {
            CommandOutputRejection::CannotWaitForApproval { .. } => {
                Self::invalid_state(rejection.to_string())
            }
            CommandOutputRejection::Workflow(error) => error,
        }
    }
}

/// Command の実行結果を受け付けた結果。
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedCommandOutput {
    /// 実行木の前進。承認待ちに入ったときは持たない。
    pub advance: Option<ExecutionAdvanceDecision>,
    /// 記録する事実。成果（`ArtifactProduced`）を先頭に、発生順に並ぶ。
    pub facts: Vec<PendingNodeFact>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeSubmitRejection {
    ExecutionNotActive,
    NodeExecutionNotFound,
    AttemptNotCurrent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderStopRejection {
    NodeExecutionNotFound,
    SessionDoesNotOwnAttempt,
    /// Stop に続く完了の握手か、Stop の事実の作成が失敗した。
    Workflow(crate::domain::workflow::WorkflowError),
}

/// 実行木が受け付けた provider の Stop。Stop を受領したことを、ほかの集約へ伝える。
///
/// 作るのは `WorkflowExecution::record_provider_stop` だけである。この値があることが、実行木が
/// その Session の Stop を受け付けたことを表す。Stop を受領したときにだけ行う操作は、この値を引数に取る
/// （`ConversationProgresses::stop_received`）。
/// 実行木が Stop と一緒に受け取った、Stop の後の会話の進み具合の候補を持つ。候補を、受け付けた Stop と
/// 別々に持ち回らないので、別の Stop の候補と取り違えない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedProviderStop {
    conversation_after_stop: crate::domain::agent_session::aggregates::ConversationAfterStop,
}

impl ReceivedProviderStop {
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        conversation_after_stop: crate::domain::agent_session::aggregates::ConversationAfterStop,
    ) -> Self {
        Self {
            conversation_after_stop,
        }
    }

    /// Stop を受領した AgentSession の ID。
    pub fn agent_session_id(&self) -> &str {
        self.conversation_after_stop.agent_session_id()
    }

    /// 実行木が Stop と一緒に受け取った、Stop の後の会話の進み具合の候補を取り出す。
    pub fn into_conversation_after_stop(
        self,
    ) -> crate::domain::agent_session::aggregates::ConversationAfterStop {
        self.conversation_after_stop
    }
}

/// agent の Stop を受理した結果。Stop は Node の状態に関係なく agent の事実として記録し、
/// `node_signal` は Node の完了シグナルとしての結果を表す。
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderStopAccepted {
    /// 受け付けた Stop。呼び出し側は、`facts` を記録し終えてから、ほかの集約へ渡す。
    pub stop: ReceivedProviderStop,
    pub node_signal: TransitionOutcome,
    /// Stop で完了の握手を進めたときの、実行木の前進。
    pub advance: Option<ExecutionAdvanceDecision>,
    /// 記録する事実。Stop の事実（`StopReceived`）を先頭に、握手に伴う事実が続く。
    pub facts: Vec<PendingNodeFact>,
}

/// Stable rejection reasons returned by aggregate admission methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionRejection {
    NotActive,
    ArtifactNotAccepted,
    /// 渡された表示名か種別が、定義のものと違う。
    DefinitionMismatch,
}

/// Replay outcomes distinguish valid application, idempotency, and contradiction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayOutcome {
    AlreadyApplied,
    Rejected(TransitionRejection),
}

/// Session も Command も始まらないまま続けて完了できる、動かす子が 0 件の Fanout の数。
const MAX_CONSECUTIVE_EMPTY_FANOUTS: usize = 1000;

enum EmptyFanoutFact {
    Started { parallel_ancestor: bool },
    ItemDefinitionsCreated,
}

/// 完了伝播の出力先。
///
/// live 経路は記録する事実と Node 起動要求を収集し、fold（事実からの導出）は
/// 状態効果のみを適用する。導出では前進（次 leaf の起動）を行わない —
/// 実際に起きた起動は事実列自身が started として語る。
enum AdvanceEffects<'a> {
    Live {
        new_id: &'a mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &'a mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        facts: &'a mut Vec<PendingNodeFact>,
        starts: &'a mut Vec<NodeStart>,
    },
    Deferred {
        facts: &'a mut Vec<PendingNodeFact>,
        next: Option<(NodeExecutionId, NodeDefinitionId)>,
    },
    Derive,
}

impl AdvanceEffects<'_> {
    fn emit(&mut self, fact: PendingNodeFact) {
        if let Self::Live { facts, .. } | Self::Deferred { facts, .. } = self {
            facts.push(fact);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafKind {
    Session,
    Command,
}

impl TryFrom<NodeKindName> for LeafKind {
    type Error = crate::domain::workflow::WorkflowError;

    fn try_from(kind: NodeKindName) -> Result<Self, Self::Error> {
        match kind {
            NodeKindName::Session => Ok(Self::Session),
            NodeKindName::Command => Ok(Self::Command),
            NodeKindName::Sequence | NodeKindName::Fanout => Err(Self::Error::invalid_state(
                "composite nodes have no leaf runtime",
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompositePreparation {
    pub node_execution_id: NodeExecutionId,
    /// 準備する合成子の定義。
    pub definition_id: NodeDefinitionId,
    /// 定義の表示名。
    pub node_name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeStart {
    Leaf(LeafStart),
    PrepareComposite(CompositePreparation),
}

impl NodeStart {
    pub fn node_execution_id(&self) -> &NodeExecutionId {
        match self {
            Self::Leaf(leaf) => &leaf.node_execution_id,
            Self::PrepareComposite(composite) => &composite.node_execution_id,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn node_name(&self) -> &str {
        match self {
            Self::Leaf(leaf) => &leaf.node_name,
            Self::PrepareComposite(composite) => &composite.node_name,
        }
    }
}

#[cfg(test)]
fn expect_leaf(start: &NodeStart) -> &LeafStart {
    match start {
        NodeStart::Leaf(leaf) => leaf,
        NodeStart::PrepareComposite(_) => {
            panic!("expected leaf runtime start")
        }
    }
}

/// 起動すべき leaf（Session / Command）実行。束縛は起動時に確定した値。
///
/// 起動する Node の定義は、NodeExecution `node_execution_id` が持つ定義である。
/// NodeExecution と、その呼び出しの入力の束縛を、1 つの値に結び付ける。作れるのは実行木だけで、
/// 呼び出し元は、別の NodeExecution の束縛を組み合わせられない。最初に渡す指示も、会話を引き継いだ
/// Session に渡す今回の指示も、実行木がこの値の束縛から作る。
#[derive(Debug, Clone, PartialEq)]
pub struct LeafStart {
    node_execution_id: NodeExecutionId,
    /// 定義の表示名。
    node_name: String,
    kind: LeafKind,
    /// 起動時に解決された入力パラメータ束縛（宣言順）。
    bindings: Vec<(String, WorkflowValue)>,
}

impl LeafStart {
    /// 起動する NodeExecution。
    pub fn node_execution_id(&self) -> &NodeExecutionId {
        &self.node_execution_id
    }

    /// 定義の表示名。
    pub fn node_name(&self) -> &str {
        &self.node_name
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExecutionAdvanceDecision {
    /// 起動すべき runtime は無い（完了・承認待ち・失敗停止・並走子待ち）。
    Persist,
    /// 合成子の準備要求と葉 runtime の起動要求。
    StartNodes(Vec<NodeStart>),
}

/// 前進の適用結果: 起動対象と、記録する事実（発生順）。
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedAdvance {
    pub decision: ExecutionAdvanceDecision,
    pub facts: Vec<PendingNodeFact>,
}

/// 導出状態にあるが、まだ実行されていない前進（reconciliation の検出結果）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingAdvance {
    /// 完了済みの子からの前進（次の子の started が無い）。
    AfterChild {
        scope_id: NodeExecutionId,
        /// 完了した子の定義。
        child: NodeDefinitionId,
    },
    /// 合成子は開始済みだが実効 entry の子が未開始。
    StartEntry { scope_id: NodeExecutionId },
    /// fanout の展開が途中で途切れている（欠けている展開座標がある）。
    ExpandFanout { scope_id: NodeExecutionId },
}

impl PendingAdvance {
    /// 前進が進める NodeExecution かスコープの ID。
    pub fn scope_id(&self) -> &NodeExecutionId {
        match self {
            PendingAdvance::StartEntry { scope_id }
            | PendingAdvance::ExpandFanout { scope_id }
            | PendingAdvance::AfterChild { scope_id, .. } => scope_id,
        }
    }
}

use crate::domain::workflow::services::history::PendingRestart;

/// Aggregate that owns the workflow execution lifecycle state.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionTree {
    state: RuntimeExecutionState,
    runtime: ExecutionTreeView,
    archive: Option<crate::domain::workflow::ArchiveRequestedFact>,
    pending_restart: Option<PendingRestart>,
    pending_empty_fanout: Option<NodeExecutionId>,
    /// 最後に Session か Command の NodeExecution を始めた後に、待たずに完了した、動かす子が 0 件の
    /// Fanout の数。Session も Command も始めていない実行木では、実行木の最初から数える。
    /// 0 に戻すのは、Session か Command の NodeExecution を始める操作と、その開始の事実の再生である。
    /// 増やすのは [`Self::count_empty_fanout_completion`] だけである。
    consecutive_empty_fanouts: usize,
    replayed: replayed_facts::ReplayedFacts,
    /// NodeExecution と Session の接続と、Session をいま使っている NodeExecution。
    /// 変えるのは、Session を最初に接続する操作（[`Self::attach_node_session`]）、引き継ぎの操作
    /// （[`Self::attach_inherited_session`]）、接続の事実の再生（[`Self::replay_session_connection`]）の
    /// 3 つだけである。
    /// 接続を持つのは、これだけである。NodeExecution も Fanout の slot も、接続を持たない。
    /// 実行木の中でも外でも、接続はここから読む（[`Self::connected_session`]）。
    session_connections: crate::domain::workflow::SessionConnections,
}

/// Read-only runtime view exposed by the aggregate.
///
/// `ExecutionTree` implements `Deref` but deliberately not `DerefMut`.
/// Adapters can inspect this projection while every mutation remains an
/// aggregate method.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionTreeView {
    pub id: String,
    pub workflow_name: String,
    /// 実行が従う workflow 定義。`items` のある Fanout が作った item ごとの定義を含む。
    pub workflow: Option<ResolvedWorkflowDefinition>,
    pub node_history: Vec<NodeHistoryEntry>,
    pub workflow_defaults: WorkflowDefaults,
    pub worktree_path: String,
    /// terminal surface の owner 鍵。worktree_path から導出しない。
    pub workspace_identity: String,
    pub repository_root: Option<String>,
    pub launched_as: ExecutionTreeLaunch,
    pub started_at: f64,
    pub updated_at: f64,
    /// アクティブな合成子実行インスタンスのスコープ（開始順。先頭が root）。
    pub scopes: Vec<ScopeRuntime>,
    pub node_executions: Vec<RuntimeNodeExecution>,
    pub request: Option<String>,
}

impl std::ops::Deref for ExecutionTree {
    type Target = ExecutionTreeView;

    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}

#[cfg(any(test, feature = "test-support"))]
impl std::ops::DerefMut for ExecutionTree {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.runtime
    }
}

impl ExecutionTree {
    pub fn validate_command_attempt(
        &self,
        node_execution_id: &NodeExecutionId,
        node_name: &str,
        attempt: u32,
    ) -> Result<(), &'static str> {
        if !self.is_active() {
            return Err("execution tree is terminal");
        }
        let node = self
            .node_execution(node_execution_id)
            .ok_or("command NodeExecution was not found")?;
        if node.kind != NodeKindName::Command
            || node.node_name != node_name
            || node.attempt != attempt
        {
            return Err("command attempt does not match");
        }
        if !node.is_active() || node.status != RuntimeNodeExecutionStatus::Running {
            return Err("command NodeExecution is no longer running");
        }
        Ok(())
    }

    pub fn workflow_definition(
        &self,
    ) -> Result<&ResolvedWorkflowDefinition, crate::domain::workflow::WorkflowError> {
        self.runtime.workflow.as_ref().ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(
                "terminal execution has no workflow definition",
            )
        })
    }

    /// ID で Node の定義を引く。item ごとの定義も引ける。
    pub fn node_definition(&self, id: &NodeDefinitionId) -> Option<&ResolvedNodeDefinition> {
        self.runtime.workflow.as_ref()?.node(id)
    }

    /// 親 `parent` の下で始める、定義 `definition` の呼び出しの、置き場所が決める扱いを返す。
    ///
    /// - `parent` が None の呼び出しは、要素を持たないので、`CallPlacement::default()` を返す。実行を始める
    ///   Node（`main`、単独の Session）の呼び出しが当たる。実行木が定義を持たなくても、同じ値を返す。
    /// - `parent` がある呼び出しは、親の NodeExecution の定義の要素から引く
    ///   （`ResolvedNodeDefinition::child_placement`）。渡すのは、`definition` の定義と、`parent` の座標
    ///   （`ExecutionParentRef::fanout_slot`）である。
    ///
    /// 親の NodeExecution が無いとき、親の定義か `definition` の定義を引けないとき、親の定義に `definition` の
    /// 置き場所の要素が無いときは None を返す。
    /// 同じ定義でも、親が違えば、違う値を返す。定義の ID だけから扱いを決める口は無い。
    fn placement_under(
        &self,
        parent: Option<&ExecutionParentRef>,
        definition: &NodeDefinitionId,
    ) -> Option<crate::domain::workflow::CallPlacement> {
        let Some(parent) = parent else {
            return Some(Default::default());
        };
        let execution = self.node_execution(&parent.parent_id)?;
        self.node_definition(&execution.definition_id)?
            .child_placement(self.node_definition(definition)?, parent.fanout_slot())
    }

    /// 新しい実行木を作る。NodeExecution はまだ無い。
    ///
    /// workspace の同定には worktree の path を使う。開始時刻と更新時刻は `started_at` にする。
    pub fn create(
        id: crate::domain::workflow::ExecutionTreeId,
        workflow: ResolvedWorkflowDefinition,
        worktree_path: String,
        repository_root: String,
        request: Option<String>,
        started_at: f64,
    ) -> Self {
        Self::restore_runtime(ExecutionTreeRestore {
            id: id.as_str().into(),
            workflow,
            workflow_defaults: WorkflowDefaults,
            workspace_identity: worktree_path.clone(),
            worktree_path,
            repository_root: Some(repository_root),
            request,
            started_at,
            updated_at: started_at,
            launched_as: ExecutionTreeLaunch::Workflow,
        })
    }

    /// 開始した直後の実行木を作る。
    ///
    /// 状態は実行中で、NodeExecution とスコープは無い。続きの状態は、開始の操作
    /// （`start_root`）か、事実の再生で作る。
    pub fn restore_runtime(restore: ExecutionTreeRestore) -> Self {
        Self {
            state: RuntimeExecutionState::Running,
            archive: None,
            pending_restart: None,
            pending_empty_fanout: None,
            consecutive_empty_fanouts: 0,
            replayed: Default::default(),
            session_connections: Default::default(),
            runtime: ExecutionTreeView {
                id: restore.id,
                workflow_name: restore.workflow.name().to_string(),
                workflow: Some(restore.workflow),
                node_history: Vec::new(),
                workflow_defaults: restore.workflow_defaults,
                worktree_path: restore.worktree_path,
                workspace_identity: restore.workspace_identity,
                repository_root: restore.repository_root,
                launched_as: restore.launched_as,
                started_at: restore.started_at,
                updated_at: restore.updated_at,
                scopes: Vec::new(),
                node_executions: Vec::new(),
                request: restore.request,
            },
        }
    }

    /// 実行木をアーカイブし、記録する事実を返す。
    ///
    /// 完了していない実行木、完了した実行木、読み込めない実行木のどれも受け付ける。
    /// アーカイブ済みの実行木では、事実を返さない。
    ///
    /// アーカイブは Node の状態を変えない。完了していない実行木は、アーカイブ中は進まず、
    /// 復元すると続きから進む。
    pub fn archive(&mut self, archived_at: f64) -> Option<crate::domain::workflow::NodeFact> {
        if self.is_archived() {
            return None;
        }
        let fact = crate::domain::workflow::ArchiveRequestedFact { archived_at };
        self.archive = Some(fact.clone());
        Some(crate::domain::workflow::NodeFact::ArchiveRequested(fact))
    }

    /// アーカイブ済みの実行木を復元し、記録する事実を返す。
    ///
    /// アーカイブされていない実行木では、事実を返さない。
    /// 復元は、実行木の状態と Node の状態を変えない。完了していない実行木は、また進む。
    pub fn restore_archive(&mut self) -> Option<crate::domain::workflow::NodeFact> {
        self.archive
            .take()
            .map(|_| crate::domain::workflow::NodeFact::RestoreRequested)
    }

    pub fn replay_archive(
        &mut self,
        archive: Option<crate::domain::workflow::ArchiveRequestedFact>,
    ) {
        self.archive = archive;
    }

    /// 実行木が archive 済みなら、その記録。
    pub fn archive_record(&self) -> Option<crate::domain::workflow::ExecutionTreeArchiveRecord> {
        self.archive.as_ref().map(
            |archive| crate::domain::workflow::ExecutionTreeArchiveRecord {
                execution_id: self.id.clone(),
                archived_at: archive.archived_at,
            },
        )
    }

    pub fn state(&self) -> &RuntimeExecutionState {
        &self.state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn node_executions(&self) -> &[RuntimeNodeExecution] {
        &self.runtime.node_executions
    }

    pub fn scope(&self, scope_id: &NodeExecutionId) -> Option<&ScopeRuntime> {
        self.runtime
            .scopes
            .iter()
            .find(|scope| scope.node_execution_id == scope_id)
    }

    fn scope_mut(&mut self, scope_id: &NodeExecutionId) -> Option<&mut ScopeRuntime> {
        self.runtime
            .scopes
            .iter_mut()
            .find(|scope| scope.node_execution_id == scope_id)
    }

    pub fn node_execution(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Option<&RuntimeNodeExecution> {
        self.runtime
            .node_executions
            .iter()
            .find(|execution| execution.id == node_execution_id)
    }

    /// `before` からの変化で、プロセスを止める AgentSession を返す。
    ///
    /// `before` では進んでいて、今は進まない Session の NodeExecution が接続している AgentSession を返す。
    /// 該当するのは、完了した実行と、新しい attempt に置き換えられた実行である。
    /// 呼び出しの `lifetime` は見ない。会話を引き継ぐ呼び出しの NodeExecution の AgentSession も、同じ規則で返す。
    /// 返すのは、その NodeExecution が、AgentSession をいま使っている NodeExecution
    /// （[`Self::session_current_node`]）であるものだけである。別の NodeExecution が引き継いだ後の
    /// AgentSession は返さない。AgentSession を接続していない NodeExecution には、何も返さない。
    /// 実行木が完了したことでは、何も返さない。完了した NodeExecution の AgentSession のプロセスを、
    /// 利用者が Terminal を開いて起こしていても、実行木の完了では止めない。
    /// 別の実行木の `before` には、何も返さない。
    /// 呼び出し側は、返った AgentSession のプロセスを止める。止める処理と、同じ AgentSession を引き継ぐ
    /// 次の呼び出しの順序は、呼び出し側が持つ。
    /// `before` で進んでいた NodeExecution だけを、今の実行木から引く。
    /// 終わった NodeExecution を、記録のたびに走査し直さない。
    pub fn newly_terminal_sessions_since(
        &self,
        before: &ExecutionTree,
    ) -> Vec<NewlyTerminalSession> {
        if self.id != before.id {
            return Vec::new();
        }
        before
            .runtime
            .node_executions
            .iter()
            .filter(|node| node.kind == NodeKindName::Session && node.is_active())
            .filter_map(|previous| {
                let current = self.node_execution(&previous.id)?;
                if current.is_active() {
                    return None;
                }
                let session_id = self.connected_session(&current.id)?;
                (self.session_current_node(session_id) == Some(&current.id)).then(|| {
                    NewlyTerminalSession {
                        node_execution_id: current.id.clone(),
                        agent_session_id: session_id.to_owned(),
                    }
                })
            })
            .collect()
    }

    /// root node の実行を開始する（起動カスケード）。
    ///
    /// root が合成子なら、そのインスタンスと配下の実効 entry の子を leaf に
    /// 到達するまで再帰的に開始する。facts には開始の事実が開始順で並ぶ。
    pub fn start_root(
        &mut self,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
    ) -> Result<AppliedAdvance, crate::domain::workflow::WorkflowError> {
        let root_name = self.workflow_definition()?.entry().clone();
        let mut facts = Vec::new();
        let mut starts = Vec::new();
        self.start_node_instance(
            None,
            &root_name,
            new_id,
            new_definition_id,
            timestamp,
            &mut facts,
            &mut starts,
        )?;
        self.runtime.updated_at = timestamp;
        Ok(AppliedAdvance {
            decision: if starts.is_empty() {
                ExecutionAdvanceDecision::Persist
            } else {
                ExecutionAdvanceDecision::StartNodes(starts)
            },
            facts,
        })
    }

    /// スコープ（または root）に、定義 `definition_id` の新しい実行インスタンスを生やす。
    /// 合成子なら配下の開始まで進み、leaf なら起動対象として starts へ積む。
    ///
    /// sequence の子なら、スコープのカーソルと開始回数を定義の ID で進める。
    #[allow(clippy::too_many_arguments)]
    fn start_node_instance(
        &mut self,
        parent_scope_id: Option<&NodeExecutionId>,
        definition_id: &NodeDefinitionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
        facts: &mut Vec<PendingNodeFact>,
        starts: &mut Vec<NodeStart>,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        if let Some(id) = self.start_until_fanout(
            parent_scope_id,
            definition_id,
            new_id,
            timestamp,
            facts,
            starts,
        )? {
            self.expand_fanout_scope(&id, new_id, new_definition_id, timestamp, facts, starts)?;
        }
        Ok(())
    }

    fn start_until_fanout(
        &mut self,
        parent_scope_id: Option<&NodeExecutionId>,
        definition_id: &NodeDefinitionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        timestamp: f64,
        facts: &mut Vec<PendingNodeFact>,
        starts: &mut Vec<NodeStart>,
    ) -> Result<Option<NodeExecutionId>, crate::domain::workflow::WorkflowError> {
        let mut parent_scope = parent_scope_id.cloned();
        let mut definition = definition_id.clone();
        loop {
            let parent_scope_id = parent_scope.as_ref();
            let definition_id = &definition;
            let node = self
                .node_definition(definition_id)
                .cloned()
                .ok_or_else(|| {
                    crate::domain::workflow::WorkflowError::invalid_state(format!(
                        "node '{definition_id}' is undefined"
                    ))
                })?;
            let attempt = match parent_scope_id {
                Some(scope_id) => {
                    // sequence の子起動専用（fanout の子は start_fanout_child_instance）。
                    let sequence = self
                        .scope_mut(scope_id)
                        .and_then(ScopeRuntime::sequence_mut)
                        .ok_or_else(|| {
                            crate::domain::workflow::WorkflowError::invalid_state(format!(
                                "sequence scope '{scope_id}' is not active"
                            ))
                        })?;
                    sequence.current_child = Some(definition_id.clone());
                    sequence.artifacts.remove(definition_id);
                    sequence.record_child_start(definition_id)
                }
                None => 1,
            };
            let id = new_id();
            let parent = parent_scope_id.map(|id| ExecutionParentRef::sequence_child(id.clone()));
            let placement = self.push_started_node(
                &node,
                attempt,
                parent.clone(),
                id.clone(),
                ConversationInheritanceRequest::Inherit,
                timestamp,
                facts,
            )?;
            let bindings = self.resolve_child_bindings(parent_scope_id, &node, None, None);
            match node.kind_name() {
                NodeKindName::Command | NodeKindName::Session => {
                    starts.push(NodeStart::Leaf(LeafStart {
                        node_execution_id: id.clone(),
                        node_name: node.name.clone(),
                        kind: LeafKind::try_from(node.kind_name())?,
                        bindings,
                    }));
                }
                NodeKindName::Sequence => {
                    let parameters = bindings;
                    self.runtime.scopes.push(ScopeRuntime {
                        node_execution_id: id.clone(),
                        definition_id: node.id.clone(),
                        parent_scope_id: parent_scope_id.cloned(),
                        parameters,
                        kind: ScopeRuntimeKind::Sequence(SequenceScopeRuntime::default()),
                    });
                    if placement.options.isolated {
                        starts.push(NodeStart::PrepareComposite(
                            self.isolated_composite_start(&id)
                                .expect("started isolated composite"),
                        ));
                        return Ok(None);
                    }
                    let entry_child = node
                        .sequence()
                        .and_then(|sequence| sequence.first())
                        .map(|child| child.node.clone())
                        .ok_or_else(|| {
                            crate::domain::workflow::WorkflowError::invalid_state(format!(
                                "sequence '{}' has no children",
                                node.name
                            ))
                        })?;
                    parent_scope = Some(id);
                    definition = entry_child;
                    continue;
                }
                NodeKindName::Fanout => {
                    let parameters = bindings;
                    self.runtime.scopes.push(ScopeRuntime {
                        node_execution_id: id.clone(),
                        definition_id: node.id.clone(),
                        parent_scope_id: parent_scope_id.cloned(),
                        parameters,
                        kind: ScopeRuntimeKind::Fanout(FanoutScopeRuntime::default()),
                    });
                    if placement.options.isolated {
                        starts.push(NodeStart::PrepareComposite(
                            self.isolated_composite_start(&id)
                                .expect("started isolated composite"),
                        ));
                        return Ok(None);
                    }
                    return Ok(Some(id));
                }
            }
            return Ok(None);
        }
    }

    /// 動かす子が 0 件の Fanout を完了にする前に呼び、待たない完了を 1 回数える。
    ///
    /// `node_execution_id` は、完了にする Fanout の NodeExecution である。数えるかどうかは、その呼び出しの
    /// 置き場所が決める扱い（`RuntimeNodeExecution::placement`）から決める。
    /// 承認を待つ呼び出し（`approval: true` を書いた要素に置いた Fanout）は数えず、上限に達していても成功する。
    /// 同じ Fanout の定義でも、`approval: true` を書いていない要素に置いた呼び出しは数える。
    ///
    /// 承認を待たない Fanout は、Session も Command も待たずに完了する。辺がそういう Fanout だけを
    /// 通って戻るループは、`loop_guard` が無いと終わらない。実行木は、その繰り返しをここで止める。
    /// [`Self::consecutive_empty_fanouts`] が [`MAX_CONSECUTIVE_EMPTY_FANOUTS`] に達していれば、数を
    /// 変えずに、`WorkflowError::Validation`
    /// （`fanout without children to run completed 1000 times in a row`）で失敗する。
    /// 達していなければ、数を 1 増やす。
    ///
    /// 呼ぶのは、動かす子が 0 件の Fanout を完了にする操作と、その完了を事実から導く再生である。
    /// 事実から作り直した実行木でも、同じ数になる。
    fn count_empty_fanout_completion(
        &mut self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        if self
            .node_execution(node_execution_id)
            .is_some_and(|n| n.placement.options.approval)
        {
            return Ok(());
        }
        if self.consecutive_empty_fanouts >= MAX_CONSECUTIVE_EMPTY_FANOUTS {
            return Err(crate::domain::workflow::WorkflowError::validation(format!(
                "fanout without children to run completed {MAX_CONSECUTIVE_EMPTY_FANOUTS} times in a row"
            )));
        }
        self.consecutive_empty_fanouts += 1;
        Ok(())
    }

    fn record_node_start_for_fanout_limit(&mut self, kind: NodeKindName) {
        if matches!(kind, NodeKindName::Session | NodeKindName::Command) {
            self.consecutive_empty_fanouts = 0;
        }
    }

    /// Fanout のスコープを展開し、子を開始する。
    ///
    /// 子ごとの動く回数は、Fanout 自身の input の値から `FanoutExpansion::resolve` が決め、スコープに持つ。
    /// 子が受け取る要素は、同じ input の値から `ResolvedFanoutSpec::item` で引く。
    /// 動かす座標が無ければ（`each` を書いた子しか無く、どの配列も空）、Fanout は即座に完了する。
    /// 完了にする前に [`Self::count_empty_fanout_completion`] を呼び、その失敗をそのまま返す。
    ///
    /// `each` を書いた子のある Fanout では、`ResolvedWorkflowDefinition::with_item_definitions` で
    /// item ごとの定義を加えた定義を作り、実行木の定義をそれに替える。
    /// item ごとの定義の ID は `new_definition_id` で振る。
    /// `NodeFact::ItemDefinitionsCreated` を Fanout の NodeExecution に付けて facts に積む。
    /// `each` を書いた子は item ごとの定義で、書かない子は読み込みで作った定義で開始する。
    fn expand_fanout_scope(
        &mut self,
        scope_id: &NodeExecutionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
        facts: &mut Vec<PendingNodeFact>,
        starts: &mut Vec<NodeStart>,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let mut current = scope_id.clone();
        loop {
            let scope_id = &current;
            let scope = self.scope(scope_id).ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(format!(
                    "fanout scope '{scope_id}' is not active"
                ))
            })?;
            let node = self
                .node_definition(&scope.definition_id)
                .cloned()
                .ok_or_else(|| {
                    crate::domain::workflow::WorkflowError::invalid_state(format!(
                        "fanout node '{}' is undefined",
                        scope.definition_id
                    ))
                })?;
            let spec = node.fanout().ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(format!(
                    "node '{}' is not a fanout",
                    node.name
                ))
            })?;
            let expansion =
                crate::domain::workflow::FanoutExpansion::resolve(spec, &scope.parameters)?;
            let slots = expansion.slots();
            let items: Vec<Option<WorkflowValue>> = slots
                .iter()
                .map(|slot| spec.item(*slot, &scope.parameters).cloned())
                .collect();
            if let Some(fanout) = self.scope_mut(scope_id).and_then(ScopeRuntime::fanout_mut) {
                fanout.expansion = Some(expansion.clone());
            }
            let mut item_definitions = HashMap::new();
            if node.is_dynamic_fanout() {
                let (workflow, records) = self.workflow_definition()?.with_item_definitions(
                    &node.id,
                    expansion.item_counts(),
                    new_definition_id,
                )?;
                item_definitions = records
                    .iter()
                    .map(|r| {
                        (
                            (r.child_index, r.item_index, r.source.clone()),
                            r.id.clone(),
                        )
                    })
                    .collect();
                self.runtime.workflow = Some(workflow);
                facts.push(self.node_fact(
                    scope_id,
                    NodeFact::ItemDefinitionsCreated(records),
                    timestamp,
                )?);
            }
            let mut coordinates = Vec::new();
            for (slot, item) in slots.into_iter().zip(items) {
                let child = &spec.children[slot.child_index].node;
                let definition = match slot.item_index {
                    Some(item_index) => {
                        item_definitions[&(slot.child_index, item_index, child.clone())].clone()
                    }
                    None => child.clone(),
                };
                coordinates.push((definition, item, slot.item_index, slot.child_index));
            }
            if coordinates.is_empty() {
                self.count_empty_fanout_completion(scope_id)?;
                let mut effects = AdvanceEffects::Deferred { facts, next: None };
                self.complete_scope(scope_id, false, &mut effects, timestamp)?;
                let AdvanceEffects::Deferred {
                    next: Some((parent, next)),
                    ..
                } = effects
                else {
                    return Ok(());
                };
                let Some(id) = self.start_until_fanout(
                    Some(&parent),
                    &next,
                    new_id,
                    timestamp,
                    facts,
                    starts,
                )?
                else {
                    return Ok(());
                };
                current = id;
                continue;
            }
            // 展開は冪等: 既に slot が生えている座標は飛ばす（reconciliation が
            // 途中で途切れた展開の続きだけを実行できるように）。
            let occupied: std::collections::HashSet<(Option<usize>, usize)> = self
                .runtime
                .node_executions
                .iter()
                .filter_map(|execution| {
                    let parent = execution.parent.as_ref()?;
                    if parent.parent_id != scope_id {
                        return None;
                    }
                    let slot = parent.fanout_slot()?;
                    Some((slot.item_index, slot.child_index))
                })
                .collect();
            for (child_name, item, item_index, child_index) in coordinates {
                if occupied.contains(&(item_index, child_index)) {
                    continue;
                }
                self.start_fanout_child_instance(
                    scope_id,
                    &child_name,
                    item,
                    item_index,
                    child_index,
                    new_id,
                    new_definition_id,
                    timestamp,
                    facts,
                    starts,
                )?;
            }
            return Ok(());
        }
    }

    /// fanout スコープに 1 slot を生やし、定義 `child` の子を開始する。
    ///
    /// `each` を書いた子では、`child` は item ごとの定義である。
    #[allow(clippy::too_many_arguments)]
    fn start_fanout_child_instance(
        &mut self,
        scope_id: &NodeExecutionId,
        child: &NodeDefinitionId,
        item: Option<WorkflowValue>,
        item_index: Option<usize>,
        child_index: usize,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
        facts: &mut Vec<PendingNodeFact>,
        starts: &mut Vec<NodeStart>,
    ) -> Result<String, crate::domain::workflow::WorkflowError> {
        let node = self.node_definition(child).cloned().ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(format!(
                "fanout child node '{child}' is undefined"
            ))
        })?;
        let scope = self.scope_mut(scope_id).ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(format!(
                "fanout scope '{scope_id}' is not active"
            ))
        })?;
        // attempt は slot（lane）ごとに 1 始まり。再試行は slot 差し替え時に採番する。
        let attempt = 1;
        let id = new_id();
        let fanout = scope.fanout_mut().ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(format!(
                "scope '{scope_id}' is not a fanout"
            ))
        })?;
        fanout.children.push(FanoutChildRuntime {
            node_execution_id: id.clone(),
            definition_id: child.clone(),
            state: FanoutChildRuntimeState::Running,
            result: None,
            artifact: None,
            contract: node.artifact().map(str::to_owned),
            token_usage: TokenUsage::default(),
            attempt,
            completed_at: None,
            item: item.clone(),
        });
        let parent = Some(ExecutionParentRef::fanout_child(
            scope_id.clone(),
            item_index,
            child_index,
        ));
        let placement = self.push_started_node(
            &node,
            attempt,
            parent,
            id.clone(),
            ConversationInheritanceRequest::Inherit,
            timestamp,
            facts,
        )?;
        match node.kind_name() {
            NodeKindName::Command | NodeKindName::Session => {
                let bindings = self.resolve_child_bindings(
                    Some(scope_id),
                    &node,
                    Some(crate::domain::workflow::FanoutSlot {
                        item_index,
                        child_index,
                    }),
                    item.as_ref(),
                );
                starts.push(NodeStart::Leaf(LeafStart {
                    node_execution_id: id.clone(),
                    node_name: node.name.clone(),
                    kind: LeafKind::try_from(node.kind_name())?,
                    bindings,
                }));
            }
            NodeKindName::Sequence => {
                let parameters = self.resolve_child_bindings(
                    Some(scope_id),
                    &node,
                    Some(crate::domain::workflow::FanoutSlot {
                        item_index,
                        child_index,
                    }),
                    item.as_ref(),
                );
                self.runtime.scopes.push(ScopeRuntime {
                    node_execution_id: id.clone(),
                    definition_id: node.id.clone(),
                    parent_scope_id: Some(scope_id.clone()),
                    parameters,
                    kind: ScopeRuntimeKind::Sequence(SequenceScopeRuntime::default()),
                });
                if placement.options.isolated {
                    starts.push(NodeStart::PrepareComposite(
                        self.isolated_composite_start(&id)
                            .expect("started isolated composite"),
                    ));
                    return Ok(id.to_string());
                }
                let entry_child = node
                    .sequence()
                    .and_then(|sequence| sequence.first())
                    .map(|child| child.node.clone())
                    .ok_or_else(|| {
                        crate::domain::workflow::WorkflowError::invalid_state(format!(
                            "sequence '{}' has no children",
                            node.name
                        ))
                    })?;
                self.start_node_instance(
                    Some(&id),
                    &entry_child,
                    new_id,
                    new_definition_id,
                    timestamp,
                    facts,
                    starts,
                )?;
            }
            NodeKindName::Fanout => {
                let parameters = self.resolve_child_bindings(
                    Some(scope_id),
                    &node,
                    Some(crate::domain::workflow::FanoutSlot {
                        item_index,
                        child_index,
                    }),
                    item.as_ref(),
                );
                self.runtime.scopes.push(ScopeRuntime {
                    node_execution_id: id.clone(),
                    definition_id: node.id.clone(),
                    parent_scope_id: Some(scope_id.clone()),
                    parameters,
                    kind: ScopeRuntimeKind::Fanout(FanoutScopeRuntime::default()),
                });
                if placement.options.isolated {
                    starts.push(NodeStart::PrepareComposite(
                        self.isolated_composite_start(&id)
                            .expect("started isolated composite"),
                    ));
                    return Ok(id.to_string());
                }
                self.expand_fanout_scope(&id, new_id, new_definition_id, timestamp, facts, starts)?;
            }
        }
        Ok(id.to_string())
    }

    /// 観測した事実を、NodeExecution に付ける形にする。
    ///
    /// 集約の操作が、状態を進めない観測（Session の接続、Command の起動、実行基盤の失敗など）の事実を
    /// 作るときに使う。状態を進める操作の事実は、その操作が自分で作って返す。
    /// 事実の同定の値（親、表示名、種類、attempt）は、NodeExecution から取る。
    /// NodeExecution が無ければ失敗する。
    fn node_fact(
        &self,
        node_execution_id: &NodeExecutionId,
        fact: NodeFact,
        timestamp: f64,
    ) -> Result<PendingNodeFact, crate::domain::workflow::WorkflowError> {
        let node = self.node_execution(node_execution_id).ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(format!(
                "node execution '{node_execution_id}' not found"
            ))
        })?;
        Ok(PendingNodeFact {
            meta: crate::domain::workflow::NodeFactMeta {
                tree_id: self.id.clone(),
                node_execution_id: node.id.clone(),
                parent_id: node.parent.as_ref().map(|p| p.parent_id.clone()),
                node_name: node.node_name.clone(),
                kind: node.kind,
                attempt: node.attempt,
            },
            timestamp,
            fact,
        })
    }

    /// NodeExecution の開始の事実を作る。
    ///
    /// 実行木の最初の NodeExecution（親が無く、attempt が 1）の事実には、実行木の構成
    /// （`TreeRootFact`）を持たせる。それ以外の事実には持たせない。
    fn started_fact(
        &self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> Result<PendingNodeFact, crate::domain::workflow::WorkflowError> {
        let node = self.node_execution(node_execution_id).ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(format!(
                "node execution '{node_execution_id}' not found"
            ))
        })?;
        let root = (node.parent.is_none() && node.attempt == 1).then(|| {
            Box::new(crate::domain::workflow::TreeRootFact {
                repository_root: self.repository_root.clone(),
                workspace_identity: self.workspace_identity.clone(),
                worktree_path: self.worktree_path.clone(),
                request: self.request.clone().unwrap_or_default(),
                workflow_name: self.workflow_name.clone(),
                definition: self.workflow.clone(),
                launched_as: self.launched_as,
            })
        });
        self.node_fact(
            node_execution_id,
            NodeFact::Started(crate::domain::workflow::StartedFact {
                definition_id: node.definition_id.clone(),
                inheritance: node.inheritance.clone(),
                parent: node.parent.clone(),
                root,
            }),
            timestamp,
        )
    }

    /// 葉の NodeExecution が完了した、または承認待ちに入ったときに記録する事実を返す。
    ///
    /// Command では、プロセスの正常終了（`ProcessExited`、exit code 0、`result_summary`）を返す。
    /// Session と合成子では何も返さない。完了と承認待ちは、ほかの事実から導出する。
    fn settled_leaf_facts(
        &self,
        node_execution_id: &NodeExecutionId,
        result_summary: Option<String>,
        timestamp: f64,
    ) -> Vec<PendingNodeFact> {
        if self
            .node_execution(node_execution_id)
            .is_some_and(|node| node.kind == NodeKindName::Command)
        {
            vec![self
                .node_fact(
                    node_execution_id,
                    NodeFact::ProcessExited(crate::domain::workflow::ProcessExitedFact {
                        exit_code: Some(0),
                        result_summary,
                        failure_reason: None,
                        failure_kind: None,
                    }),
                    timestamp,
                )
                .expect("settled command exists")]
        } else {
            Vec::new()
        }
    }

    /// 実行木が完了した事実を作る。実行木の最初の NodeExecution に付ける。
    fn execution_completed_fact(&self, timestamp: f64) -> PendingNodeFact {
        let root = self
            .node_executions
            .first()
            .expect("completed execution has a root node");
        self.node_fact(&root.id, NodeFact::ExecutionCompleted, timestamp)
            .expect("root belongs to this execution")
    }

    /// provider の Stop を受けた事実を作る。
    ///
    /// `handshake` は、この Stop の後に進めた完了の握手の結果である。握手が NodeExecution を
    /// 完了させていたら、完了時の result_summary と token_usage を事実に持たせる。
    /// 握手を進めていないとき（None）と、握手が完了させていないときは、どちらも持たせない。
    /// `activity_after_stop` は、Stop を受けた後の Session の活動である。そのまま事実に持たせる。
    fn stop_received_fact(
        &self,
        node_execution_id: &NodeExecutionId,
        handshake: Option<&AppliedNodeCompletionHandshake>,
        activity_after_stop: crate::domain::agent_session::AgentSessionActivity,
        timestamp: f64,
    ) -> Result<PendingNodeFact, crate::domain::workflow::WorkflowError> {
        let completed = handshake
            .filter(|h| h.completed)
            .and_then(|_| self.node_execution(node_execution_id));
        self.node_fact(
            node_execution_id,
            NodeFact::StopReceived(crate::domain::workflow::StopReceivedFact {
                result_summary: completed.and_then(|n| n.result_summary.clone()),
                token_usage: completed.and_then(|n| n.token_usage.clone()),
                activity_after_stop,
            }),
            timestamp,
        )
    }

    /// 定義 `node` の NodeExecution を、親 `parent` の下で開始し、`started_fact` が作る開始の事実を facts に積む。
    /// 始めた呼び出しの、置き場所が決める扱いを返す。
    ///
    /// 呼び出しの扱いは、`parent` と `node` から引く（[`Self::placement_under`]）。引けないときは
    /// `WorkflowError::InvalidState`（`definition <定義の ID> is not a child of its parent`）で失敗する。
    /// 引いた扱いは、NodeExecution に持たせる（`RuntimeNodeExecution::placement`）。
    /// NodeExecution の会話と worktree の始まり方（[`ConversationInheritance`]）を、次の値から作って
    /// （`ConversationInheritance::for_call`）、NodeExecution に持たせ、開始の事実に記録する。
    /// - 会話を引き継ぐ範囲。呼び出しの扱いの `lifetime` である。
    /// - 会話を引き継ぐ相手（[`Self::conversation_source`]）。
    /// - 専用の worktree。呼び出しの扱いの `isolated` が真なら、NodeExecution の ID と attempt から決める。
    ///   同じ定義でも、`isolated: true` を書いていない要素の呼び出しは、専用の worktree を持たない。
    ///   会話を引き継ぐ相手があっても、相手の worktree は引き継がない。会話を引き継ぐ呼び出しも、
    ///   引き継がない呼び出しと同じ決め方の作業場所で動く。
    ///
    /// 専用の worktree を持つ呼び出しで、実行木が repository の root を持たないときは、worktree を
    /// 決められないので `WorkflowError::InvalidState` で失敗する。
    #[allow(clippy::too_many_arguments)]
    fn push_started_node(
        &mut self,
        node: &ResolvedNodeDefinition,
        attempt: u32,
        parent: Option<ExecutionParentRef>,
        node_execution_id: NodeExecutionId,
        request: ConversationInheritanceRequest,
        timestamp: f64,
        facts: &mut Vec<PendingNodeFact>,
    ) -> Result<crate::domain::workflow::CallPlacement, crate::domain::workflow::WorkflowError>
    {
        let placement = self
            .placement_under(parent.as_ref(), &node.id)
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(format!(
                    "definition {} is not a child of its parent",
                    node.id
                ))
            })?;
        let source = self
            .conversation_source(node, parent.as_ref(), placement.lifetime, request)
            .map(|source| source.id.clone());
        let worktree =
            crate::domain::workflow::WorktreeInheritance::new(placement.options.isolated)
                .for_attempt(
                    self.runtime.repository_root.as_deref(),
                    &node_execution_id,
                    attempt,
                )
                .map_err(crate::domain::workflow::WorkflowError::invalid_state)?;
        let inheritance = ConversationInheritance::for_call(placement.lifetime, source, worktree);
        self.record_node_start_for_fanout_limit(node.kind_name());
        self.runtime.node_executions.push(RuntimeNodeExecution {
            inheritance,
            placement,
            id: node_execution_id.clone(),
            execution_id: self.runtime.id.clone(),
            definition_id: node.id.clone(),
            node_name: node.name.clone(),
            kind: node.kind_name(),
            attempt,
            status: RuntimeNodeExecutionStatus::Running,
            superseded_by: None,
            display_command: None,
            shell: None,
            cwd: None,
            artifact: None,
            result_summary: None,
            token_usage: None,
            parent: parent.clone(),
            completion_signals: NodeCompletionSignalState::Pending,
            started_at: timestamp,
            completed_at: None,
        });
        facts.push(self.started_fact(&node_execution_id, timestamp)?);
        self.runtime.updated_at = timestamp;
        Ok(placement)
    }

    /// 定義 `node` を親 `parent` の下で始める呼び出しが、会話を引き継ぐ相手を返す。相手が無ければ None を返す。
    ///
    /// `lifetime` は、その呼び出しの要素の会話を引き継ぐ範囲である。`request` が `StartFresh` のときは、
    /// 前の会話を捨てるので、相手は無い。
    /// `Inherit` のときは、`node` と同じ定義の ID を持ち、それより前に始めた NodeExecution を、新しい順に見る。
    /// 置き場所は問わない。同じ定義を複数の Sequence に置いた定義では、別の Sequence の下の NodeExecution も見る。
    /// そのうち、範囲に入るもの（`SessionLifetime::inherits_from`）だけを相手の候補にする。範囲に入るかは、
    /// 前の NodeExecution の呼び出しの範囲（`RuntimeNodeExecution::placement` の `lifetime`）と、前の
    /// NodeExecution が今回の呼び出しと同じ Sequence の同じ実行の中で始まったかで決まる。
    /// - `Scoped` の呼び出しは、同じ Sequence の同じ実行の中の NodeExecution だけを候補にする。
    /// - `Singleton` の呼び出しは、`Singleton` の要素から始めた NodeExecution だけを候補にする。`Transient` か
    ///   `Scoped` の要素から始めた NodeExecution は、間に挟まっていても飛ばして、その前を見る。
    ///
    /// 候補のうち、Session を接続している最初のものを相手にする。
    /// 相手を見つける前に、候補が `Fresh` の NodeExecution だったら、それより前は見ない。捨てた会話を、後の
    /// attempt が拾わないためである。範囲に入らない NodeExecution は、`Fresh` でも、見るのを止めない。
    /// 前の NodeExecution が、今回の呼び出しと同じ Sequence の同じ実行の中で始まったかは、親の NodeExecution
    /// （`ExecutionParentRef::parent_id`）が `parent` と同じかで決める。Sequence が実行し直されたときは、
    /// 親の NodeExecution は別になる。
    /// 会話を引き継がない呼び出し（`SessionLifetime::reuses_conversation` が偽）には、相手が無い。
    /// Fanout の子の呼び出しと、実行を始める Node の呼び出しが当たる。`each` を書いた子とその下の
    /// Node は、item ごと、Fanout の実行ごとに定義の ID が違うので、Fanout の別の実行と別の item の
    /// NodeExecution は相手にならない。
    fn conversation_source(
        &self,
        node: &ResolvedNodeDefinition,
        parent: Option<&ExecutionParentRef>,
        lifetime: crate::domain::workflow::SessionLifetime,
        request: ConversationInheritanceRequest,
    ) -> Option<&RuntimeNodeExecution> {
        if request == ConversationInheritanceRequest::StartFresh || !lifetime.reuses_conversation()
        {
            return None;
        }
        for previous in self
            .runtime
            .node_executions
            .iter()
            .rev()
            .filter(|previous| previous.definition_id == node.id)
        {
            let same_sequence = parent
                .zip(previous.parent.as_ref())
                .is_some_and(|(current, prior)| current.parent_id == prior.parent_id);
            if !lifetime.inherits_from(previous.placement.lifetime, same_sequence) {
                continue;
            }
            if self.connected_session(&previous.id).is_some() {
                return Some(previous);
            }
            if matches!(previous.inheritance, ConversationInheritance::Fresh { .. }) {
                break;
            }
        }
        None
    }

    /// NodeExecution `node_execution_id` が後を継ぐ相手を返す。会話を引き継ごうとする相手である。
    /// 作業場所は引き継がない。
    ///
    /// 相手は、NodeExecution を始めるときに決めて、開始の事実に記録してある
    /// （[`ConversationInheritance::source`]）。記録した相手を返すだけで、定義も、ほかの NodeExecution の
    /// 状態も見ない。定義を解釈できない保存済みの実行木でも、同じ相手を返す。
    pub fn inheritance_source(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Option<&RuntimeNodeExecution> {
        self.node_execution(
            self.node_execution(node_execution_id)?
                .inheritance
                .source()?,
        )
    }

    /// スコープ `scope_id` の Fanout の、座標 `slot` の子がその回に受け取る要素を返す。
    ///
    /// 要素は、スコープが持つ Fanout 自身の input の値から `ResolvedFanoutSpec::item` で引く。
    /// スコープが無いとき、Fanout のスコープでないとき、要素の無い座標は None である。
    fn fanout_slot_item(
        &self,
        scope_id: &NodeExecutionId,
        slot: crate::domain::workflow::FanoutSlot,
    ) -> Option<WorkflowValue> {
        let scope = self.scope(scope_id)?;
        let spec = self.node_definition(&scope.definition_id)?.fanout()?;
        spec.item(slot, &scope.parameters).cloned()
    }

    /// 親スコープの解決空間から children エントリの inputs を束縛する。
    /// 供給元スコープの規則: sequence の子 = 兄弟 Artifact / 親パラメータ /
    /// `request`、fanout の子 = 親パラメータ / `request` / `items`。
    ///
    /// children エントリは、親スコープの合成子の定義から引く。
    /// Sequence の子は、子の定義の ID で引く。
    /// Fanout の子は、slot の `child_index` で引く。`items` のある Fanout の子は item ごとの定義で
    /// 実行するので、その ID では親の children エントリを引けない。
    fn resolve_child_bindings(
        &self,
        parent_scope_id: Option<&NodeExecutionId>,
        node: &ResolvedNodeDefinition,
        slot: Option<crate::domain::workflow::FanoutSlot>,
        item: Option<&WorkflowValue>,
    ) -> Vec<(String, WorkflowValue)> {
        let Some(id) = parent_scope_id else {
            return Vec::new();
        };
        let Some(scope) = self.scope(id) else {
            return Vec::new();
        };
        let Some(parent) = self.node_definition(&scope.definition_id) else {
            return Vec::new();
        };
        let request = WorkflowValue::String(self.request.clone().unwrap_or_default());
        match &scope.kind {
            ScopeRuntimeKind::Sequence(sequence) => {
                let parameters = scope.parameters.iter().cloned().collect();
                let entry = parent.sequence().and_then(|seq| seq.child(&node.id));
                let artifacts = sequence
                    .artifacts
                    .iter()
                    .filter_map(|(id, a)| Some((id.clone(), a.artifact.clone()?)))
                    .collect();
                workflow_reference::resolve_entry_bindings(entry, &request, &parameters, &artifacts)
            }
            ScopeRuntimeKind::Fanout(_) => {
                let entry = parent
                    .fanout()
                    .and_then(|f| f.children.get(slot?.child_index));
                use crate::domain::workflow::ResolvedInputSource;
                let parameters = scope.parameters.iter().filter(|(key,_)| {
                    entry.is_some_and(|child|child.inputs.iter().any(|(_,source)|{
                       matches!(source,ResolvedInputSource::ParentParameter{parameter,..} if parameter==key)
                    }))
                }).cloned().collect();
                workflow_reference::resolve_fanout_child_bindings(
                    entry,
                    &parameters,
                    Some(&request),
                    item,
                )
            }
        }
    }

    /// 子の定義 `completed_child` の完了を受けてスコープを前進させる（実行木の前進の中核）。
    ///
    /// スコープの合成子の定義はスコープの `definition_id` で引き、行き先は定義の ID である。
    fn advance_scope_after_child(
        &mut self,
        scope_id: &NodeExecutionId,
        completed_child: &NodeDefinitionId,
        effects: &mut AdvanceEffects<'_>,
        timestamp: f64,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let Some(scope) = self.scope(scope_id) else {
            // スコープが既に確定している（例: 失敗停止後の遅延完了）。前進しない。
            return Ok(());
        };
        let node = self.node_definition(&scope.definition_id).ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(format!(
                "composite node '{}' is undefined",
                scope.definition_id
            ))
        })?;
        let counts = scope
            .sequence()
            .map(|sequence| &sequence.child_counts)
            .cloned()
            .unwrap_or_default();
        let slot_count = scope
            .fanout()
            .and_then(|fanout| fanout.expansion.as_ref())
            .map(crate::domain::workflow::FanoutExpansion::slot_count);
        let route = self.advance_composite(scope_id, node, completed_child, &counts, slot_count)?;
        match route {
            Some(crate::domain::workflow::RouteDecision::TransitionTo(next)) => {
                if let AdvanceEffects::Deferred { next: pending, .. } = effects {
                    *pending = Some((scope_id.clone(), next));
                } else if let AdvanceEffects::Live {
                    new_id,
                    new_definition_id,
                    facts,
                    starts,
                } = effects
                {
                    self.start_node_instance(
                        Some(scope_id),
                        &next,
                        &mut **new_id,
                        &mut **new_definition_id,
                        timestamp,
                        facts,
                        starts,
                    )?;
                }
            }
            Some(crate::domain::workflow::RouteDecision::Completed) => {
                self.complete_scope(scope_id, false, effects, timestamp)?
            }
            None => {}
        }
        Ok(())
    }

    /// 合成子インスタンスの既定完了条件成立後の処遇。
    ///
    /// `approval: true` を書いた要素の呼び出しなら承認待ちで停止し（`approved = true` で承認後の
    /// 続きを実行）、それ以外は成果を確定して親スコープへ前進を伝播する。
    /// 合成子の定義はスコープの `definition_id` で引き、イベントの `node_name` は定義の表示名、
    /// 親スコープへ渡す成果と前進は定義の ID で扱う。
    fn complete_scope(
        &mut self,
        scope_id: &NodeExecutionId,
        approved: bool,
        effects: &mut AdvanceEffects<'_>,
        timestamp: f64,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let scope = self.scope(scope_id).cloned().ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(format!(
                "scope '{scope_id}' is not active"
            ))
        })?;
        let node = self
            .node_definition(&scope.definition_id)
            .cloned()
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(format!(
                    "composite node '{}' is undefined",
                    scope.definition_id
                ))
            })?;
        let slot_count = scope
            .fanout()
            .and_then(|fanout| fanout.expansion.as_ref())
            .map(crate::domain::workflow::FanoutExpansion::slot_count);
        let status = self
            .node_execution(scope_id)
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(
                    "composite execution is missing",
                )
            })?
            .status;
        let Some((status, artifact_value)) =
            self.finish_composite(scope_id, &node, status, approved, slot_count)?
        else {
            return Ok(());
        };
        if status == RuntimeNodeExecutionStatus::WaitingApproval {
            self.mark_node_waiting_approval(scope_id, timestamp);
            return Ok(());
        }

        let (contract, result, token_usage) = match &scope.kind {
            ScopeRuntimeKind::Sequence(_) => (None, None, None),
            ScopeRuntimeKind::Fanout(fanout) => {
                let mut combined = TokenUsage::default();
                for child in &fanout.children {
                    combined.add(&child.token_usage);
                }
                (None, Some("complete".to_string()), Some(combined))
            }
        };
        let artifact_value = self.with_worktree_artifact(scope_id, artifact_value);
        let scope_attempt = self
            .node_execution(scope_id)
            .map(|execution| execution.attempt)
            .unwrap_or(1);
        if self.node_execution(scope_id).is_some_and(|execution| {
            execution.status == RuntimeNodeExecutionStatus::WaitingApproval
        }) {
            let _ = self.mark_node_running(scope_id, timestamp);
        }
        if let Some(node) = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|node| node.id == *scope_id)
        {
            node.result_summary = result.clone();
        }
        let _ = self.complete_node_execution(
            scope_id,
            artifact_value.clone(),
            token_usage.clone(),
            timestamp,
        );
        self.runtime
            .scopes
            .retain(|active| active.node_execution_id != scope_id);

        match scope.parent_scope_id.as_ref() {
            None => {
                let _ = self.complete();
                effects.emit(self.execution_completed_fact(timestamp));
                self.runtime.updated_at = timestamp;
            }
            Some(parent_scope_id) => {
                self.record_child_result_in_scope(
                    parent_scope_id,
                    scope_id,
                    RuntimeArtifact {
                        definition_id: scope.definition_id.clone(),
                        attempt: scope_attempt,
                        session_id: None,
                        result,
                        artifact: artifact_value,
                        contract,
                        token_usage,
                        completed_at: timestamp,
                    },
                    timestamp,
                );
                let parent_scope_id = parent_scope_id.clone();
                self.advance_scope_after_child(
                    &parent_scope_id,
                    &scope.definition_id,
                    effects,
                    timestamp,
                )?;
            }
        }
        Ok(())
    }

    /// 子（leaf または合成子インスタンス）の成果を親スコープへ記録する。
    fn record_child_result_in_scope(
        &mut self,
        scope_id: &NodeExecutionId,
        child_execution_id: &NodeExecutionId,
        artifact: RuntimeArtifact,
        timestamp: f64,
    ) {
        let Some(scope) = self.scope_mut(scope_id) else {
            return;
        };
        match &mut scope.kind {
            ScopeRuntimeKind::Sequence(sequence) => {
                sequence.record_child_result(artifact);
            }
            ScopeRuntimeKind::Fanout(fanout) => {
                if let Some(slot) = fanout
                    .children
                    .iter_mut()
                    .find(|slot| slot.node_execution_id == child_execution_id)
                {
                    let _ = slot.complete(
                        artifact.result,
                        artifact.artifact,
                        artifact.contract,
                        artifact.token_usage.unwrap_or_default(),
                        timestamp,
                    );
                }
            }
        }
        self.runtime.updated_at = timestamp;
    }

    /// leaf の完了確定と、そこからの前進の伝播。
    fn apply_leaf_completion(
        &mut self,
        node_execution_id: &NodeExecutionId,
        effects: &mut AdvanceEffects<'_>,
        timestamp: f64,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let node = self
            .node_execution(node_execution_id)
            .cloned()
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(format!(
                    "node execution '{node_execution_id}' disappeared"
                ))
            })?;
        let parent_scope_id = node.parent.as_ref().map(|parent| parent.parent_id.clone());
        // submit 済みの成果（スコープ / slot に記録済み）を完了値として読む。
        let (artifact, contract, result, token_usage) =
            self.pending_leaf_result(&node, parent_scope_id.as_ref());
        let artifact = self.with_worktree_artifact(node_execution_id, artifact);
        if self
            .node_execution(node_execution_id)
            .is_some_and(|execution| {
                execution.status == RuntimeNodeExecutionStatus::WaitingApproval
            })
        {
            let _ = self.mark_node_running(node_execution_id, timestamp);
        }
        if self.complete_node_execution(
            node_execution_id,
            artifact.clone(),
            token_usage.clone(),
            timestamp,
        ) != TransitionOutcome::Applied
        {
            return Err(crate::domain::workflow::WorkflowError::invalid_state(
                format!("node execution '{node_execution_id}' cannot complete"),
            ));
        }
        if self.runtime.workflow.is_none() {
            return Ok(());
        }
        for fact in self.settled_leaf_facts(node_execution_id, result.clone(), timestamp) {
            effects.emit(fact);
        }
        let session_id = self.connected_session(node_execution_id).map(str::to_owned);
        self.runtime.node_history.push(NodeHistoryEntry {
            node_name: node.node_name.clone(),
            completed_at: timestamp,
            result: result.clone(),
            session_id: session_id.clone(),
            token_usage: token_usage.clone(),
            artifact: artifact.clone(),
            attempt: node.attempt,
            fanout_children: None,
            state: crate::domain::workflow::NODE_STATUS_COMPLETED.to_string(),
        });
        match parent_scope_id.as_ref() {
            None => {
                // 単独実行の root leaf: workflow 完了。
                let _ = self.complete();
                effects.emit(self.execution_completed_fact(timestamp));
                self.runtime.updated_at = timestamp;
            }
            Some(scope_id) => {
                self.record_child_result_in_scope(
                    scope_id,
                    node_execution_id,
                    RuntimeArtifact {
                        definition_id: node.definition_id.clone(),
                        attempt: node.attempt,
                        session_id,
                        result,
                        artifact,
                        contract,
                        token_usage,
                        completed_at: timestamp,
                    },
                    timestamp,
                );
                let scope_id = scope_id.clone();
                self.advance_scope_after_child(&scope_id, &node.definition_id, effects, timestamp)?;
            }
        }
        Ok(())
    }

    /// 完了前の leaf に紐づく成果（submit / command 出力で記録済み）を読む。
    fn pending_leaf_result(
        &self,
        node: &RuntimeNodeExecution,
        parent_scope_id: Option<&NodeExecutionId>,
    ) -> (
        Option<WorkflowValue>,
        Option<String>,
        Option<String>,
        Option<TokenUsage>,
    ) {
        let scope = parent_scope_id.and_then(|id| self.scope(id));
        match scope.map(|scope| &scope.kind) {
            Some(ScopeRuntimeKind::Fanout(fanout)) => fanout
                .children
                .iter()
                .find(|slot| slot.node_execution_id == node.id)
                .map(|slot| {
                    (
                        slot.artifact.clone().or_else(|| node.artifact.clone()),
                        slot.contract.clone(),
                        slot.result.clone().or_else(|| node.result_summary.clone()),
                        (slot.token_usage != TokenUsage::default())
                            .then(|| slot.token_usage.clone())
                            .or_else(|| node.token_usage.clone()),
                    )
                })
                .unwrap_or((
                    node.artifact.clone(),
                    None,
                    node.result_summary.clone(),
                    node.token_usage.clone(),
                )),
            Some(ScopeRuntimeKind::Sequence(sequence)) => sequence
                .artifacts
                .get(&node.definition_id)
                .filter(|output| output.attempt == node.attempt)
                .map(|output| {
                    (
                        output.artifact.clone().or_else(|| node.artifact.clone()),
                        output.contract.clone(),
                        output
                            .result
                            .clone()
                            .or_else(|| node.result_summary.clone()),
                        output
                            .token_usage
                            .clone()
                            .or_else(|| node.token_usage.clone()),
                    )
                })
                .unwrap_or((
                    node.artifact.clone(),
                    None,
                    node.result_summary.clone(),
                    node.token_usage.clone(),
                )),
            None => (
                node.artifact.clone(),
                None,
                node.result_summary.clone(),
                node.token_usage.clone(),
            ),
        }
    }

    /// leaf の入力束縛を現在のスコープ状態から解決し直す（再起動 / 復旧用）。
    pub fn leaf_start_for(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<LeafStart, crate::domain::workflow::WorkflowError> {
        let node_execution = self.node_execution(node_execution_id).ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state(format!(
                "node execution '{node_execution_id}' was not found"
            ))
        })?;
        let node = self
            .node_definition(&node_execution.definition_id)
            .cloned()
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(format!(
                    "node '{}' is undefined",
                    node_execution.node_name
                ))
            })?;
        let parent_scope_id = node_execution
            .parent
            .as_ref()
            .map(|parent| parent.parent_id.clone());
        let item = parent_scope_id
            .as_ref()
            .and_then(|scope_id| self.scope(scope_id))
            .and_then(ScopeRuntime::fanout)
            .and_then(|fanout| {
                fanout
                    .children
                    .iter()
                    .find(|slot| slot.node_execution_id == node_execution_id)
            })
            .and_then(|slot| slot.item.clone());
        let bindings = self.resolve_child_bindings(
            parent_scope_id.as_ref(),
            &node,
            node_execution
                .parent
                .as_ref()
                .and_then(ExecutionParentRef::fanout_slot),
            item.as_ref(),
        );
        Ok(LeafStart {
            node_execution_id: node_execution_id.clone(),
            node_name: node.name.clone(),
            kind: LeafKind::try_from(node.kind_name())?,
            bindings,
        })
    }

    /// 利用者が Terminal を開いた、プロセスが居ない Session `session_id` を、だれが起こすかを決める。
    ///
    /// 読み込めない実行木（[`Self::unreadable_reason`]）は `AgentSession` を返す。読み込めない実行木は
    /// NodeExecution を持たないので、新しい attempt に置き換えることはできない。
    /// できるのは同じ会話で起こすことだけで、それを受け付けるかは AgentSession が決める。
    /// 実行木を読み込めないときも、その Session を開いて同じ会話を再開できるようにするためである。
    /// 読み込めた実行木は、Session をいま使っている NodeExecution（[`Self::session_current_node`]）を
    /// 入れた `ExecutionTree` を返す。その Session を接続した NodeExecution が無ければ
    /// `WorkflowError::NotFound` で失敗する。
    pub fn session_resume_owner(
        &self,
        session_id: &str,
    ) -> Result<SessionResumeOwner, crate::domain::workflow::WorkflowError> {
        if self.unreadable_reason().is_some() {
            return Ok(SessionResumeOwner::AgentSession);
        }
        self.session_current_node(session_id)
            .cloned()
            .map(SessionResumeOwner::ExecutionTree)
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::NotFound(format!("Session {session_id}"))
            })
    }

    /// Session の再開で作った attempt `restarted` の起動が、失敗を記録していないかを確かめる。
    ///
    /// `restarted` から `superseded_by` をたどった、いちばん新しい attempt を見る。起動の再試行は、attempt を
    /// 置き換えるためである。その attempt が、失敗を記録していなければ、成功する。記録していれば、その理由を
    /// 入れた `WorkflowError::RestartedAttemptNotStarted` で失敗する。
    /// Session のプロセスが起動したかは、ここでは決めない。Session を接続しているかも、見ない。Session の
    /// 接続は起動より前に記録され、起動の失敗は記録できないことがあるためである。起動したことは、Session を
    /// 起動する手順が、起動したときに知らせる。失敗の記録が無いまま起動していないことは、その知らせを
    /// 受け取る側が表す（`AgentSessionOpenFailure::SuccessorNotStarted`）。
    /// 呼ぶのは、起動と、起動の自動の再試行が終わった後である。
    /// `restarted` が実行木に無ければ `WorkflowError::NotFound` で失敗する。
    pub fn ensure_restarted_attempt_started(
        &self,
        restarted: &NodeExecutionId,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        use crate::domain::workflow::WorkflowError;
        let mut current = restarted;
        loop {
            let node = self
                .node_execution(current)
                .ok_or_else(|| WorkflowError::NotFound(format!("NodeExecution {current}")))?;
            match &node.superseded_by {
                Some(next) => current = next,
                None => return self.replayed.ensure_started(current),
            }
        }
    }

    /// NodeExecution `node_execution_id` が後を継いだ attempt が接続した Session の ID を、新しい順に返す。
    ///
    /// 後を継いだ attempt は、`superseded_by` が `node_execution_id` を指す NodeExecution である。その
    /// NodeExecution が後を継いだ attempt も、同じようにたどる。Session を接続していない attempt は飛ばす。
    /// 後を継いだ attempt が無ければ、空である。
    /// たどるたびに、この実行木の NodeExecution を探す。後を継いだ attempt を引く索引は持たない。置き換えの
    /// 関係を表すのは、`superseded_by` だけにするためである。探すのは、Session の起動 1 回につき 1 度である。
    /// 起動する Session が、どの Session の後を継ぐかとして、Session を起動する内容に入れる
    /// （`NodeSessionLaunch::succeeded_sessions`）。
    pub fn superseded_sessions(&self, node_execution_id: &NodeExecutionId) -> Vec<String> {
        let mut current = node_execution_id;
        let mut sessions = Vec::new();
        for (successor, previous) in self
            .node_executions
            .iter()
            .rev()
            .filter_map(RuntimeNodeExecution::replacement)
        {
            if successor != current {
                continue;
            }
            if let Some(session) = self.connected_session(previous) {
                sessions.push(session.to_owned());
            }
            current = previous;
        }
        sessions
    }

    /// 会話の再開を受け付けられる NodeExecution `node_execution_id` と、接続している Session の ID を返す。
    ///
    /// 受け付けるのは、Session を接続している、Session の NodeExecution だけである。この規則は、
    /// ここだけが持つ。観測した値から再開か置き換えかを決めるとき（[`Self::session_resume_action`]）も、
    /// プロセスを起こす直前に確かめ直すとき（[`Self::admit_session_resume`]）も、ここを通す。
    /// NodeExecution が無ければ `NodeExecutionNotFound`、Session の NodeExecution でなければ `NotSession`、
    /// Session を接続していなければ `SessionNotConnected` で失敗する。
    pub(super) fn resumable_session(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<(&RuntimeNodeExecution, &str), SessionResumeRejection> {
        let node = self
            .node_execution(node_execution_id)
            .ok_or(SessionResumeRejection::NodeExecutionNotFound)?;
        if node.kind != NodeKindName::Session {
            return Err(SessionResumeRejection::NotSession);
        }
        let session_id = self
            .connected_session(node_execution_id)
            .ok_or(SessionResumeRejection::SessionNotConnected)?;
        Ok((node, session_id))
    }

    fn recreates_worktree(&self, id: &NodeExecutionId) -> bool {
        self.node_execution(id).is_some_and(|node| {
            node.kind == NodeKindName::Session && node.inheritance.own_worktree().is_some()
        })
    }

    /// NodeExecution が、同じ会話を使い続けるか、新しい attempt に置き換わるかを、Node の状態ではなく
    /// 事実から決める。
    ///
    /// 実行木が決めるのは、この 2 つのどちらにするかだけである。プロセスを起こすか、居るプロセスを
    /// そのまま使うかは、ここでは決めない。それを決めるのは AgentSession だけである
    /// （`AgentSession::workflow_process_action`）。
    ///
    /// 決めるのは、会話の再開を受け付けられる NodeExecution（[`Self::resumable_session`]）についてだけである。
    /// Session を接続していない NodeExecution は、`continuity` と `presence` が何であっても
    /// [`SessionResumeRejection::SessionNotConnected`] で失敗する。使い続ける会話も、失った会話も無いので、
    /// 会話を失ったことを理由にした置き換えも受け付けない。
    /// 同じ会話を使い続けられる（`continuity` が [`ConversationContinuity::Resumable`]）なら、
    /// 同じ会話を使い続ける。会話を使い続けられるかは、プロセスが居るかどうか（`presence`）に
    /// よらないので、このとき `presence` は見ない。
    /// そうでないときは、新しい attempt に置き換えるかを決める。置き換えるのは、プロセスが居ないと
    /// 確かめられている（`presence` が `ConfirmedAbsent`）ときだけである。プロセスが居るか、
    /// 居るかどうか分からないときは [`SessionResumeRejection::ProcessPresent`] で失敗する。
    /// プロセスが居ないと確かめられていて、進んでいる実行木の、置き換えられる NodeExecution なら、
    /// 新しい attempt にする。置き換えられないときは [`SessionResumeRejection::Unrecoverable`] で失敗する。
    /// `presence` には、この実行木を読んだ後に観測した値を渡す。
    /// 親や実行木から借りた worktree が無いときは、新しい attempt もそこで動けないため Unrecoverable を返す。
    pub fn session_resume_action(
        &self,
        node_execution_id: &NodeExecutionId,
        presence: crate::domain::workflow::NodeProcessPresence,
        continuity: ConversationContinuity,
    ) -> Result<SessionResumeAction, SessionResumeRejection> {
        let (node, session_id) = self.resumable_session(node_execution_id)?;
        if continuity == ConversationContinuity::Resumable {
            return Ok(SessionResumeAction::ResumeConversation {
                session_id: session_id.to_owned(),
            });
        }
        if presence != crate::domain::workflow::NodeProcessPresence::ConfirmedAbsent {
            return Err(SessionResumeRejection::ProcessPresent);
        }
        if continuity == ConversationContinuity::WorktreeMissing
            && !self.recreates_worktree(node_execution_id)
        {
            return Err(SessionResumeRejection::Unrecoverable);
        }
        if self.is_active() && node.can_restart() {
            return Ok(SessionResumeAction::RestartAttempt);
        }
        Err(SessionResumeRejection::Unrecoverable)
    }

    /// leaf attempt の再実行。
    ///
    /// 記録する事実として、再実行の指示（`RetryRequested`）と新しい attempt の開始の事実を返す。
    /// 再実行できないときは None を返す。再実行の指示の事実を作れないときは失敗する。
    /// `inheritance` は、新しい attempt が前の会話を引き継ぐか、捨てるかの指定である。呼ぶのは、
    /// 集約の入口である `restart_attempt` と `restart_for_startup_retry` だけである。
    fn restart_node_attempt_at(
        &mut self,
        node_execution_id: &NodeExecutionId,
        new_node_execution_id: NodeExecutionId,
        inheritance: ConversationInheritanceRequest,
        timestamp: f64,
    ) -> Result<Option<RestartedNodeAttempt>, crate::domain::workflow::WorkflowError> {
        let Some(mut restarted) = self.restart_leaf_attempt_at(
            node_execution_id,
            new_node_execution_id,
            inheritance,
            timestamp,
        ) else {
            return Ok(None);
        };
        restarted.facts.insert(
            0,
            self.node_fact(node_execution_id, NodeFact::RetryRequested, timestamp)?,
        );
        Ok(Some(restarted))
    }

    /// leaf attempt を新しい attempt に置き換え、新しい attempt の開始の事実を持たせて返す。
    fn restart_leaf_attempt_at(
        &mut self,
        node_execution_id: &NodeExecutionId,
        new_node_execution_id: NodeExecutionId,
        inheritance: ConversationInheritanceRequest,
        timestamp: f64,
    ) -> Option<RestartedNodeAttempt> {
        if !self.is_active() {
            return None;
        }
        let target = self
            .node_execution(node_execution_id)
            .filter(|execution| !execution.kind.is_composite_kind())
            .cloned()?;
        if !target.can_restart() {
            return None;
        }
        self.leaf_start_for(node_execution_id).ok()?;
        if self.request_node_restart_with(
            node_execution_id,
            timestamp,
            RuntimeNodeExecution::can_restart,
        ) != TransitionOutcome::Applied
        {
            return None;
        }
        self.state = RuntimeExecutionState::Running;

        let parent_scope_id = target
            .parent
            .as_ref()
            .map(|parent| parent.parent_id.clone());
        let new_attempt = match parent_scope_id.as_ref() {
            Some(scope_id) => match self.scope_mut(scope_id)?.sequence_mut() {
                Some(sequence) => sequence.record_child_start(&target.definition_id),
                // fanout: attempt は slot（lane）が所有する。
                None => target.attempt.saturating_add(1),
            },
            None => target.attempt.saturating_add(1),
        };
        let fanout_child = target.is_fanout_child();
        // fanout slot は新しい attempt の slot へ差し替える。
        if fanout_child {
            if let Some(fanout) = parent_scope_id
                .as_ref()
                .and_then(|scope_id| self.scope_mut(scope_id))
                .and_then(ScopeRuntime::fanout_mut)
            {
                if let Some(slot) = fanout
                    .children
                    .iter_mut()
                    .find(|slot| slot.node_execution_id == node_execution_id)
                {
                    slot.node_execution_id = new_node_execution_id.clone();
                    slot.state = FanoutChildRuntimeState::Running;
                    slot.result = None;
                    slot.artifact = None;
                    slot.token_usage = TokenUsage::default();
                    slot.attempt = new_attempt;
                    slot.completed_at = None;
                }
            }
        }
        let node_def = self.node_definition(&target.definition_id).cloned()?;
        let mut facts = Vec::new();
        self.push_started_node(
            &node_def,
            new_attempt,
            target.parent.clone(),
            new_node_execution_id.clone(),
            inheritance,
            timestamp,
            &mut facts,
        )
        .ok()?;
        self.supersede_node_execution(node_execution_id, &new_node_execution_id, timestamp);
        let attempt = self.node_execution(&new_node_execution_id).cloned()?;
        let leaf = self.leaf_start_for(&new_node_execution_id).ok()?;
        Some(RestartedNodeAttempt {
            attempt,
            fanout_child,
            leaf,
            facts,
        })
    }

    /// Node `node_name` への承認の対象を決める。
    ///
    /// 既に承認が記録されているときは None を返す（することが無い）。
    /// 承認の対象が無く、承認も記録されていないときは、承認対象の解決の失敗をそのまま返す。
    pub fn approval_target(
        &self,
        node_name: &str,
        node_execution_id: Option<&NodeExecutionId>,
    ) -> Result<Option<ApprovalAttemptTarget>, crate::domain::workflow::WorkflowError> {
        match self.resolve_approval_attempt_target(node_name, node_execution_id) {
            Ok(target) => Ok(Some(target)),
            Err(_) if self.approval_recorded(node_name, node_execution_id) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// 承認対象の解決。WaitingApproval のアクティブな NodeExecution を、
    /// 実行木上の位置に関係なく承認対象にできる。
    ///
    /// 対象の呼び出しが、`approval: true` を書いた要素の呼び出しでないとき
    /// （`RuntimeNodeExecution::placement` の `options` の `approval` が偽）は、
    /// `WorkflowError::UnauthorizedApprovalTarget`（`child does not declare approval: true`）で失敗する。
    fn resolve_approval_attempt_target(
        &self,
        node_name: &str,
        node_execution_id: Option<&NodeExecutionId>,
    ) -> Result<ApprovalAttemptTarget, crate::domain::workflow::WorkflowError> {
        if !self.is_active() {
            return Err(crate::domain::workflow::WorkflowError::invalid_state(
                "workflow execution is not active",
            ));
        }
        let candidates = self
            .runtime
            .node_executions
            .iter()
            .filter(|attempt| attempt.node_name == node_name && attempt.is_active())
            .collect::<Vec<_>>();
        let target = if let Some(node_execution_id) = node_execution_id {
            candidates
                .into_iter()
                .find(|attempt| attempt.id == node_execution_id)
                .ok_or_else(|| {
                    crate::domain::workflow::WorkflowError::UnauthorizedApprovalTarget(format!(
							"active NodeExecution '{node_execution_id}' for node '{node_name}' was not found"
						))
                })?
        } else {
            match candidates.as_slice() {
                [target] => *target,
                [] => {
                    return Err(crate::domain::workflow::WorkflowError::invalid_state(
                        format!("node '{node_name}' has no active execution"),
                    ));
                }
                multiple => {
                    let ids = multiple
                        .iter()
                        .map(|attempt| attempt.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(crate::domain::workflow::WorkflowError::invalid_state(
						format!(
							"node '{node_name}' has {} active executions; node_execution_id is required; candidates: [{ids}]",
							multiple.len()
						),
					));
                }
            }
        };
        if !target.status.accepts_approval(true) {
            return Err(
                crate::domain::workflow::WorkflowError::UnauthorizedApprovalTarget(format!(
                    "NodeExecution '{}' is not waiting for approval",
                    target.id
                )),
            );
        }
        if !target.placement.options.approval {
            return Err(
                crate::domain::workflow::WorkflowError::UnauthorizedApprovalTarget(
                    "child does not declare approval: true".to_string(),
                ),
            );
        }
        Ok(ApprovalAttemptTarget {
            node_execution_id: target.id.clone(),
            node_name: target.node_name.clone(),
            kind: target.kind,
            session_id: self.connected_session(&target.id).map(str::to_owned),
            attempt: target.attempt,
            parent: target.parent.clone(),
            artifact: target.artifact.clone(),
        })
    }

    /// 承認の適用: 対象の完了を確定し、実行木を前進させる。
    ///
    /// 記録する事実は、`comment` を持つ承認の事実（`ApprovalGranted`）を先頭に、前進に伴う事実が続く。
    pub fn apply_approval(
        &mut self,
        target_node_execution_id: &NodeExecutionId,
        comment: Option<String>,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
    ) -> Result<AppliedAdvance, crate::domain::workflow::WorkflowError> {
        let target = self
            .node_execution(target_node_execution_id)
            .cloned()
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(format!(
                    "node execution '{target_node_execution_id}' disappeared"
                ))
            })?;
        if !target.status.accepts_approval(true) {
            return Err(crate::domain::workflow::WorkflowError::invalid_state(
                format!("NodeExecution '{target_node_execution_id}' is not waiting for approval"),
            ));
        }
        let mut facts = Vec::new();
        let mut starts = Vec::new();
        match target.kind {
            NodeKindName::Command | NodeKindName::Session => {
                self.apply_leaf_completion(
                    target_node_execution_id,
                    &mut AdvanceEffects::Live {
                        new_id,
                        new_definition_id,
                        facts: &mut facts,
                        starts: &mut starts,
                    },
                    timestamp,
                )?;
            }
            NodeKindName::Sequence | NodeKindName::Fanout => {
                self.complete_scope(
                    target_node_execution_id,
                    true,
                    &mut AdvanceEffects::Live {
                        new_id,
                        new_definition_id,
                        facts: &mut facts,
                        starts: &mut starts,
                    },
                    timestamp,
                )?;
            }
        }
        self.runtime.updated_at = timestamp;
        facts.insert(
            0,
            self.node_fact(
                target_node_execution_id,
                NodeFact::ApprovalGranted(crate::domain::workflow::ApprovalGrantedFact { comment }),
                timestamp,
            )?,
        );
        Ok(AppliedAdvance {
            decision: if starts.is_empty() {
                ExecutionAdvanceDecision::Persist
            } else {
                ExecutionAdvanceDecision::StartNodes(starts)
            },
            facts,
        })
    }

    /// 定義 `definition_id` の NodeExecution を開始する。集約の内側の操作で、開始の事実の再生だけが使う。
    /// 後を継ぐ相手を確かめていない `inheritance` を受け取るので、集約の外には出さない。
    ///
    /// `node_name` は定義の表示名、`kind` は定義の種別である。
    /// 実行木が定義を持つときは、渡された表示名と種別が定義のものと違えば `DefinitionMismatch` で拒否する。
    /// `placement` は、この呼び出しの置き場所が決める扱いである。NodeExecution に持たせる
    /// （`RuntimeNodeExecution::placement`）。実行木が定義を持つのに `placement` が None のとき
    /// （親の定義に、この定義を指す要素が無い）と、`inheritance` が、`placement` の `lifetime` と、`options` の `isolated` の
    /// 呼び出しの NodeExecution が持てる値でないとき（[`ConversationInheritance::conforms_to`]）も、同じく拒否する。
    /// 定義を読めない終わった実行木の再生では、記録の表示名と種別と `inheritance` をそのまま使い、
    /// NodeExecution は `CallPlacement::default()` を持つ。
    /// `inheritance` は、NodeExecution の会話と worktree の始まり方で、開始の事実が記録した値を渡す。
    /// worktree も、後を継ぐ相手も、ここでは決め直さない。どちらも NodeExecution を始める操作
    /// （`push_started_node`）が決めて、開始の事実に記録した値である。
    #[allow(clippy::too_many_arguments)]
    fn begin_node_attempt(
        &mut self,
        definition_id: NodeDefinitionId,
        node_name: String,
        kind: NodeKindName,
        attempt: u32,
        parent: Option<ExecutionParentRef>,
        node_execution_id: NodeExecutionId,
        inheritance: ConversationInheritance,
        placement: Option<crate::domain::workflow::CallPlacement>,
        timestamp: f64,
    ) -> Result<String, TransitionRejection> {
        if !self.is_active() {
            return Err(TransitionRejection::NotActive);
        }
        if self.runtime.workflow.as_ref().is_some_and(|w| {
            w.node(&definition_id)
                .is_none_or(|n| n.name != node_name || n.kind_name() != kind)
                || placement
                    .is_none_or(|p| !inheritance.conforms_to(p.lifetime, p.options.isolated))
        }) {
            return Err(TransitionRejection::DefinitionMismatch);
        }
        let id = node_execution_id;
        if self
            .node_executions
            .iter()
            .any(|execution| execution.id == id)
        {
            return Ok(id.to_string());
        }
        self.record_node_start_for_fanout_limit(kind);
        self.runtime.node_executions.push(RuntimeNodeExecution {
            inheritance,
            placement: placement.unwrap_or_default(),
            id: id.clone(),
            execution_id: self.runtime.id.clone(),
            definition_id,
            node_name,
            kind,
            attempt,
            status: RuntimeNodeExecutionStatus::Running,
            superseded_by: None,
            display_command: None,
            shell: None,
            cwd: None,
            artifact: None,
            result_summary: None,
            token_usage: None,
            parent,
            completion_signals: NodeCompletionSignalState::Pending,
            started_at: timestamp,
            completed_at: None,
        });
        self.runtime.updated_at = timestamp;
        Ok(id.to_string())
    }

    /// NodeExecution に AgentSession を接続する。
    ///
    /// 接続したときは、記録する事実として接続の事実（`SessionAttached`）を返す。
    /// 事実は初回の指示を受け付けた接続として作り、provider の Session と transcript は持たせない。
    /// 接続を受け付けないときは、何も変えずに None を返す。
    ///
    /// 受け付けるのは、その NodeExecution が Session の NodeExecution（種別が `NodeKindName::Session`）で、
    /// Node の process を起動できる状態（[`Self::can_start_node_process`]）のときだけである。実行木が進んでいて、
    /// NodeExecution が実行中で、まだ Session を接続していないときである。承認待ちの NodeExecution には
    /// 接続しない。Command と合成子の NodeExecution には接続しない。Session を接続済みの NodeExecution には、
    /// 同じ Session も、別の Session も接続しない。NodeExecution が接続する Session は、1 つだけである。
    /// 加えて、Session `session_id` を、別の NodeExecution がすでに使っているとき
    /// （[`Self::session_current_node`]）は受け付けない。使われている Session を別の NodeExecution に
    /// 接続できるのは、引き継ぎ（[`Self::attach_inherited_session`]）だけである。
    ///
    /// Session を接続済みかと、Session が使われているかは `SessionConnections::attach` が決める。
    /// 接続したときは、その Session をいま使っている NodeExecution が、この NodeExecution になる。
    /// 事実を記録するときに通す。接続の事実の再生は [`Self::replay_session_connection`] が反映し、
    /// この操作は通さない。
    /// 集約の外からは呼べない。外からの入口は、用意した Session と宛先を 1 つの値で受け取る
    /// [`Self::attach_prepared_session`] だけである。
    fn attach_node_session(
        &mut self,
        node_execution_id: &NodeExecutionId,
        session_id: String,
        timestamp: f64,
    ) -> Result<Option<PendingNodeFact>, crate::domain::workflow::WorkflowError> {
        if !self.can_start_node_process(node_execution_id)
            || !self
                .node_execution(node_execution_id)
                .is_some_and(|node| node.kind == NodeKindName::Session)
            || !self
                .session_connections
                .attach(node_execution_id, &session_id)
        {
            return Ok(None);
        }
        self.runtime.updated_at = timestamp;
        self.node_fact(
            node_execution_id,
            NodeFact::SessionAttached(crate::domain::workflow::SessionAttachedFact {
                session_id,
                provider_session_id: None,
                transcript_ref: None,
                initial_instruction_admitted: true,
            }),
            timestamp,
        )
        .map(Some)
    }

    /// replay: 接続の事実（`SessionAttached`、`SessionInherited`）が記録した接続を反映する。
    ///
    /// 反映するかは `SessionConnections::replay_connection` だけが決める。Session の状態の導出
    /// （`TreeSessionFacts`）が通す関数と同じなので、同じ事実からは、同じ接続になる。
    /// 引き継ぎの事実は、記録した相手が、その Session をいま使っている NodeExecution のときだけ反映する。
    /// 反映する前に、事実が接続として成り立つかを、その関数が確かめる。照らす値（定義の ID、開始の事実が
    /// 記録した引き継ぐ相手）は、この実行木の Session の NodeExecution から渡す。成り立たない事実は、壊れた記録なので、
    /// 理由を返して失敗する。事実を再生する側は、ほかの事実の失敗と同じく、実行木を読み込めないものにする。
    /// NodeExecution の状態は確かめない。それは、事実を記録するときに [`Self::attach_node_session`] と
    /// [`Self::attach_inherited_session`] が決めたことで、再生は決め直さない。
    /// 接続の事実でない `record` では、何も変えない。
    /// 返す値は、`SessionConnections::replay_connection` が作った、反映した結果である。事実を再生する側は、
    /// Session の状態を導くところへ、この値をそのまま渡す。
    /// 呼べるのは、事実を再生する workflow の domain だけである。
    pub(in crate::domain::workflow) fn replay_session_connection<'a>(
        &'a mut self,
        record: &'a crate::domain::workflow::NodeFactRecord,
        timestamp: f64,
    ) -> Result<crate::domain::workflow::ReplayedFact<'a>, SessionConnectionError> {
        let nodes = &self.runtime.node_executions;
        let replayed = self
            .session_connections
            .replay_connection(record, |id| Self::started_session(nodes, id))?;
        if replayed.connected() {
            self.runtime.updated_at = timestamp;
        }
        Ok(replayed)
    }

    /// Session の NodeExecution `id` の、開始の事実が記録した値（[`Self::started_session`]）を返す。
    ///
    /// Session の NodeExecution でなければ None を返す。AgentSession の項目を決めるときに、定義を
    /// ここから引く。作業場所は [`Self::started_workplace_of`] から引く。
    pub fn started_session_of(
        &self,
        id: &NodeExecutionId,
    ) -> Option<crate::domain::workflow::StartedSession<'_>> {
        Self::started_session(&self.runtime.node_executions, id)
    }

    /// NodeExecution `id` の作業場所を、開始の事実が記録した値から決める。
    ///
    /// NodeExecution 自身から root へ向かう順に親を引いて決める（`StartedWorkplace::of_chain`）。
    /// [`Self::execution_worktree_path`] と同じ規則で決まる。NodeExecution が無いときと、作業場所が決まる前に
    /// 親を引けなかったときは、`StartedWorkplace::Unknown` を返す。
    /// AgentSession の項目を決めるときに、Session をいま使っている NodeExecution の作業場所を、ここから引く。
    /// 接続を記録する操作と、接続の事実の再生は、作業場所を使わないので、ここを呼ばない。
    pub fn started_workplace_of(&self, id: &NodeExecutionId) -> StartedWorkplace<'_> {
        let nodes = &self.runtime.node_executions;
        let find = |id: &NodeExecutionId| nodes.iter().find(|node| node.id == id).ok_or(());
        StartedWorkplace::of_chain(
            std::iter::successors(Some(find(id)), |node| {
                let parent = node.as_ref().ok()?.parent.as_ref()?;
                Some(find(&parent.parent_id))
            })
            .map(|node| node.map(|node| &node.inheritance)),
        )
    }

    /// `nodes` のうち、Session の NodeExecution `id` の、接続と照らす値（`StartedSession`）を返す。
    ///
    /// Session の NodeExecution でなければ None を返す。接続を記録する操作
    /// （[`Self::attach_inherited_session`]）と、接続の事実の再生（[`Self::replay_session_connection`]）が、
    /// 同じ値を `SessionConnections` に渡す。作業場所は含めない。接続の可否は、作業場所で変わらない。
    pub(super) fn started_session<'n>(
        nodes: &'n [RuntimeNodeExecution],
        id: &NodeExecutionId,
    ) -> Option<crate::domain::workflow::StartedSession<'n>> {
        nodes
            .iter()
            .find(|node| node.id == id && node.kind == NodeKindName::Session)
            .map(|node| crate::domain::workflow::StartedSession {
                definition_id: &node.definition_id,
                inheritance_source: node.inheritance.source(),
            })
    }

    /// Command の起動を NodeExecution に記録する。
    ///
    /// 記録する事実として、起動の事実（`CommandSpawned`）を返す。
    /// 表示用のコマンドを既に持っていて書き換えなかったときも、事実は返す。
    pub fn record_node_display_command(
        &mut self,
        node_execution_id: &NodeExecutionId,
        display_command: String,
        shell: Option<String>,
        cwd: Option<String>,
        timestamp: f64,
    ) -> Result<PendingNodeFact, crate::domain::workflow::WorkflowError> {
        if let Some(execution) = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|execution| execution.id == node_execution_id)
        {
            if execution.prepare_command(display_command.clone(), shell.clone(), cwd.clone())
                == TransitionOutcome::Applied
            {
                self.runtime.updated_at = timestamp;
            }
        }
        self.node_fact(
            node_execution_id,
            NodeFact::CommandSpawned(crate::domain::workflow::CommandSpawnedFact {
                display_command,
                shell,
                cwd,
            }),
            timestamp,
        )
    }

    /// 完了を保留したまま node の成果を記録する（submit / command 出力）。
    ///
    /// 記録先は node の親スコープ（sequence の兄弟空間 / fanout の slot）。
    /// 同じ attempt への既存記録とはフィールド単位でマージする（Artifact と
    /// 結果 summary / token usage が別の事実として届くため）。
    #[allow(clippy::too_many_arguments)]
    pub fn record_pending_result(
        &mut self,
        node_execution_id: &NodeExecutionId,
        result: Option<String>,
        artifact: Option<WorkflowValue>,
        contract: Option<String>,
        token_usage: Option<TokenUsage>,
        timestamp: f64,
    ) -> TransitionOutcome {
        let artifact = artifact.map(|value| {
            self.with_worktree_artifact(node_execution_id, Some(value))
                .expect("provided artifact")
        });
        let session_id = self.connected_session(node_execution_id).map(str::to_owned);
        let Some(execution) = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|execution| execution.id == node_execution_id)
        else {
            return TransitionOutcome::NotApplicable;
        };
        if let Some(value) = &artifact {
            execution.artifact = Some(value.clone());
        }
        if let Some(value) = &result {
            execution.result_summary = Some(value.clone());
        }
        if let Some(usage) = &token_usage {
            execution.token_usage = Some(usage.clone());
        }
        let definition_id = execution.definition_id.clone();
        let attempt = execution.attempt;
        let parent_scope_id = execution
            .parent
            .as_ref()
            .map(|parent| parent.parent_id.clone());
        let Some(scope_id) = parent_scope_id else {
            self.runtime.updated_at = timestamp;
            return TransitionOutcome::Applied;
        };
        let Some(scope) = self.scope_mut(&scope_id) else {
            return TransitionOutcome::NotApplicable;
        };
        match &mut scope.kind {
            ScopeRuntimeKind::Fanout(fanout) => {
                let Some(slot) = fanout
                    .children
                    .iter_mut()
                    .find(|slot| slot.node_execution_id == node_execution_id)
                else {
                    return TransitionOutcome::NotApplicable;
                };
                if result.is_some() {
                    slot.result = result;
                }
                if artifact.is_some() {
                    slot.artifact = artifact;
                }
                if contract.is_some() {
                    slot.contract = contract;
                }
                if let Some(usage) = token_usage {
                    slot.token_usage = usage;
                }
            }
            ScopeRuntimeKind::Sequence(sequence) => {
                let existing = sequence
                    .artifacts
                    .get(&definition_id)
                    .filter(|entry| entry.attempt == attempt);
                let merged = RuntimeArtifact {
                    definition_id: definition_id.clone(),
                    attempt,
                    session_id,
                    result: result.or_else(|| existing.and_then(|entry| entry.result.clone())),
                    artifact: artifact
                        .or_else(|| existing.and_then(|entry| entry.artifact.clone())),
                    contract: contract
                        .or_else(|| existing.and_then(|entry| entry.contract.clone())),
                    token_usage: token_usage
                        .or_else(|| existing.and_then(|entry| entry.token_usage.clone())),
                    completed_at: timestamp,
                };
                sequence.artifacts.insert(definition_id, merged);
            }
        }
        self.runtime.updated_at = timestamp;
        TransitionOutcome::Applied
    }

    pub fn replay_artifact_produced(
        &mut self,
        node_execution_id: &NodeExecutionId,
        node_name: &str,
        contract: Option<String>,
        value: WorkflowValue,
        timestamp: f64,
    ) -> TransitionOutcome {
        let Some(execution) = self
            .runtime
            .node_executions
            .iter()
            .find(|execution| execution.id == node_execution_id)
        else {
            return TransitionOutcome::NotApplicable;
        };
        if execution.node_name != node_name {
            return TransitionOutcome::Rejected(TransitionRejection::ArtifactNotAccepted);
        }
        if execution.artifact.as_ref() == Some(&value) {
            return TransitionOutcome::AlreadyApplied;
        }
        if execution.kind.is_composite_kind() {
            // 合成子インスタンスの成果（fanout 集約 / sequence 統合 map）は
            // NodeCompleted の replay で親へ渡る。ここでは自身に記録するだけ。
            if let Some(execution) = self
                .runtime
                .node_executions
                .iter_mut()
                .find(|execution| execution.id == node_execution_id)
            {
                execution.artifact = Some(value);
            }
            self.runtime.updated_at = timestamp;
            return TransitionOutcome::Applied;
        }
        self.record_pending_result(
            node_execution_id,
            None,
            Some(value),
            contract,
            None,
            timestamp,
        )
    }

    /// 提出された成果を NodeExecution に受け付ける。
    ///
    /// 記録する事実として、成果の事実（`ArtifactProduced`）を返す。
    /// NodeExecution が無いか動いていないとき、成果を受け付けられないときは失敗する。
    #[allow(clippy::too_many_arguments)]
    fn apply_submitted_output(
        &mut self,
        _node_name: String,
        node_execution_id: &NodeExecutionId,
        _attempt: u32,
        _session_id: Option<String>,
        contract: String,
        output: WorkflowValue,
        result: Option<String>,
        timestamp: f64,
    ) -> Result<PendingNodeFact, crate::domain::workflow::WorkflowError> {
        let outcome = match self
            .runtime
            .node_executions
            .iter()
            .find(|execution| execution.id == node_execution_id)
        {
            Some(execution) if execution.is_active() => self.record_pending_result(
                node_execution_id,
                result,
                Some(output.clone()),
                Some(contract.clone()),
                None,
                timestamp,
            ),
            _ => TransitionOutcome::NotApplicable,
        };
        if outcome != TransitionOutcome::Applied {
            return Err(crate::domain::workflow::WorkflowError::invalid_state(
                format!("node execution '{node_execution_id}' disappeared during Submit"),
            ));
        }
        self.node_fact(
            node_execution_id,
            NodeFact::ArtifactProduced(crate::domain::workflow::ArtifactProducedFact {
                contract: Some(contract),
                value: output,
                request_id: None,
            }),
            timestamp,
        )
    }

    /// NodeExecution の完了シグナル Submit を受け付ける。
    ///
    /// Submit を初めて受けたときは、記録する事実として Submit の事実（`SubmitReceived`）を返す。
    /// 既に受けていたときは事実を返さない。Submit を受け付けられないときは、
    /// `InvalidState("node execution '<id>' cannot accept Submit")` で失敗する。
    fn record_node_submit(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> Result<Option<PendingNodeFact>, crate::domain::workflow::WorkflowError> {
        match self.record_node_completion_signal(
            node_execution_id,
            NodeCompletionSignal::Submit,
            timestamp,
        ) {
            TransitionOutcome::Applied => self
                .node_fact(
                    node_execution_id,
                    NodeFact::SubmitReceived(crate::domain::workflow::SubmitReceivedFact {
                        request_id: None,
                    }),
                    timestamp,
                )
                .map(Some),
            TransitionOutcome::AlreadyApplied => Ok(None),
            _ => Err(crate::domain::workflow::WorkflowError::invalid_state(
                format!("node execution '{node_execution_id}' cannot accept Submit"),
            )),
        }
    }

    pub fn mark_node_waiting_approval(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> TransitionOutcome {
        let Some(execution) = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|execution| execution.id == node_execution_id)
        else {
            return TransitionOutcome::NotApplicable;
        };
        let outcome = execution.wait_for_approval();
        if outcome == TransitionOutcome::Applied {
            self.runtime.updated_at = timestamp;
        }
        outcome
    }

    pub fn mark_node_running(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> TransitionOutcome {
        let Some(execution) = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|execution| execution.id == node_execution_id)
        else {
            return TransitionOutcome::NotApplicable;
        };
        let outcome = execution.resume_after_approval();
        if outcome == TransitionOutcome::Applied {
            self.runtime.updated_at = timestamp;
        }
        outcome
    }

    /// 古い実行 `predecessor_id` を、新しい attempt `successor_id` に置き換えられた実行にする。
    fn supersede_node_execution(
        &mut self,
        predecessor_id: &NodeExecutionId,
        successor_id: &NodeExecutionId,
        timestamp: f64,
    ) {
        if let Some(predecessor) = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|node| node.id == predecessor_id)
        {
            let _ = predecessor.supersede(successor_id, timestamp);
        }
    }

    /// 再実行の指示を再生する。
    ///
    /// 直後に再生される新しい attempt の開始を、置き換えとして扱えるように、対象を覚える。
    /// 古い実行を置き換えられた実行にするのは、新しい attempt の開始を再生するときである。
    pub fn request_node_retry(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> TransitionOutcome {
        // replay 用の restart 対応付け: 直後の NodeStarted を fresh visit ではなく
        // restart として適用させる（NodeRetryRequested と NodeStarted は同一
        // バッチで追記されるため、対応は常に直後の 1 件）。
        self.pending_restart =
            self.node_execution(node_execution_id)
                .map(|target| PendingRestart {
                    node_execution_id: target.id.clone(),
                    definition_id: target.definition_id.clone(),
                    parent_scope_id: target
                        .parent
                        .as_ref()
                        .map(|parent| parent.parent_id.clone()),
                });
        if self.runtime.workflow.is_none() {
            if self.node_execution(node_execution_id).is_none() {
                return TransitionOutcome::NotApplicable;
            }
            self.runtime.updated_at = timestamp;
            return TransitionOutcome::Applied;
        }
        self.request_node_restart_with(
            node_execution_id,
            timestamp,
            RuntimeNodeExecution::can_restart,
        )
    }

    fn request_node_restart_with(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
        admission: fn(&RuntimeNodeExecution) -> bool,
    ) -> TransitionOutcome {
        let Some(target) = self
            .runtime
            .node_executions
            .iter()
            .find(|execution| execution.id == node_execution_id)
        else {
            return TransitionOutcome::NotApplicable;
        };
        if !admission(target) {
            return TransitionOutcome::NotApplicable;
        }
        let target_is_active = target.is_active();
        let target_definition_id = target.definition_id.clone();
        let parent_scope_id = target
            .parent
            .as_ref()
            .map(|parent| parent.parent_id.clone());
        let target_is_fanout_child = target.is_fanout_child();
        if target_is_active && target_is_fanout_child {
            if let Some(slot) = parent_scope_id
                .as_ref()
                .and_then(|scope_id| self.scope_mut(scope_id))
                .and_then(ScopeRuntime::fanout_mut)
                .and_then(|fanout| {
                    fanout
                        .children
                        .iter_mut()
                        .find(|slot| slot.node_execution_id == node_execution_id)
                })
            {
                let _ = slot.interrupt(timestamp);
            }
        }
        // 同スコープに残る古い成果を消す（新しい attempt が上書きする前提を保つ）。
        if let Some(sequence) = parent_scope_id
            .as_ref()
            .and_then(|scope_id| self.scope_mut(scope_id))
            .and_then(ScopeRuntime::sequence_mut)
        {
            sequence.artifacts.remove(&target_definition_id);
        }
        self.runtime.updated_at = timestamp;
        TransitionOutcome::Applied
    }

    pub fn complete_node_execution(
        &mut self,
        node_execution_id: &NodeExecutionId,
        artifact: Option<WorkflowValue>,
        token_usage: Option<TokenUsage>,
        timestamp: f64,
    ) -> TransitionOutcome {
        let Some(execution) = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|execution| execution.id == node_execution_id)
        else {
            return TransitionOutcome::NotApplicable;
        };
        let outcome = execution.complete(artifact, token_usage, timestamp);
        if outcome == TransitionOutcome::Applied {
            self.runtime.updated_at = timestamp;
        }
        outcome
    }

    pub fn complete_standalone_session_node(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> TransitionOutcome {
        if self.runtime.launched_as != ExecutionTreeLaunch::Session {
            return TransitionOutcome::NotApplicable;
        }
        let Some(node) = self.runtime.node_executions.iter_mut().find(|node| {
            node.id == node_execution_id
                && node.kind == NodeKindName::Session
                && node.parent.is_none()
        }) else {
            return TransitionOutcome::NotApplicable;
        };
        if node.completed_with_result() {
            return TransitionOutcome::AlreadyApplied;
        }
        if !node.status.can_complete_standalone(
            self.runtime.launched_as,
            node.kind,
            node.parent.is_none(),
        ) {
            return TransitionOutcome::NotApplicable;
        }
        node.status = RuntimeNodeExecutionStatus::Completed;
        node.completed_at = Some(timestamp);
        self.runtime.updated_at = timestamp;
        TransitionOutcome::Applied
    }

    pub fn record_node_completion_signal(
        &mut self,
        node_execution_id: &NodeExecutionId,
        signal: NodeCompletionSignal,
        timestamp: f64,
    ) -> TransitionOutcome {
        let Some(execution) = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|execution| execution.id == node_execution_id)
        else {
            return TransitionOutcome::NotApplicable;
        };
        let outcome = execution.record_completion_signal(signal);
        if outcome == TransitionOutcome::Applied {
            self.runtime.updated_at = timestamp;
        }
        outcome
    }

    /// provider の Stop を受け付ける。
    ///
    /// `conversation_after_stop` は、Stop を受けた後の会話の進み具合の候補である
    /// （`ConversationProgresses::stopped`）。Stop を受けた Session は、候補の AgentSession
    /// （`ConversationAfterStop::agent_session_id`）である。
    /// NodeExecution `node_execution_id` が、その Session をいま使っている NodeExecution
    /// （[`Self::session_current_node`]）でなければ、`SessionDoesNotOwnAttempt` で失敗し、何も記録しない。
    /// 前の NodeExecution は、引き継がれた後も Session の ID を持ち続けるので、Session の ID の一致では
    /// 確かめない。
    /// Stop が NodeExecution の完了シグナルとして新しく適用されたときは、続けて完了の握手を進める。
    /// NodeExecution の完了は、候補の活動によらない。提出済みの NodeExecution は、サブエージェントが
    /// 動作中でも、Stop で完了する。
    /// 候補の活動（`ConversationAfterStop::activity`）を、Stop の事実に持たせる
    /// （[`Self::stop_received_fact`]）。Session の活動は、Stop の事実で、この活動になる
    /// （`SessionActivity::after_fact`）。Stop の受領とその後の活動を 1 つの事実で記録するので、間に、
    /// 別の活動は読めない。
    /// 記録する事実は、Stop の事実（`StopReceived`）を先頭に、握手に伴う事実が続く。
    /// 受け付けたら、候補を、受け付けた Stop（[`ReceivedProviderStop`]）に持たせて返す。受け付けなかったら、
    /// 候補は残らない。
    pub fn record_provider_stop(
        &mut self,
        node_execution_id: &NodeExecutionId,
        conversation_after_stop: crate::domain::agent_session::aggregates::ConversationAfterStop,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
    ) -> Result<ProviderStopAccepted, ProviderStopRejection> {
        if !self
            .runtime
            .node_executions
            .iter()
            .any(|execution| execution.id == node_execution_id)
        {
            return Err(ProviderStopRejection::NodeExecutionNotFound);
        }
        if self.session_current_node(conversation_after_stop.agent_session_id())
            != Some(node_execution_id)
        {
            return Err(ProviderStopRejection::SessionDoesNotOwnAttempt);
        }
        let node_signal = if self.is_active() {
            self.record_node_completion_signal(
                node_execution_id,
                NodeCompletionSignal::Stop,
                timestamp,
            )
        } else {
            TransitionOutcome::NotApplicable
        };
        let handshake = if node_signal == TransitionOutcome::Applied {
            Some(
                self.apply_node_completion_handshake(
                    node_execution_id,
                    new_id,
                    new_definition_id,
                    timestamp,
                )
                .map_err(ProviderStopRejection::Workflow)?,
            )
        } else {
            None
        };
        let mut facts = vec![self
            .stop_received_fact(
                node_execution_id,
                handshake.as_ref(),
                conversation_after_stop.activity(),
                timestamp,
            )
            .map_err(ProviderStopRejection::Workflow)?];
        let advance = handshake.and_then(|applied| {
            facts.extend(applied.facts);
            applied.advance
        });
        Ok(ProviderStopAccepted {
            stop: ReceivedProviderStop {
                conversation_after_stop,
            },
            node_signal,
            advance,
            facts,
        })
    }

    pub fn admit_node_submit(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<NodeSubmitTarget, NodeSubmitRejection> {
        if !self.is_active() {
            return Err(NodeSubmitRejection::ExecutionNotActive);
        }
        let execution = self
            .runtime
            .node_executions
            .iter()
            .find(|execution| execution.id == node_execution_id)
            .ok_or(NodeSubmitRejection::NodeExecutionNotFound)?;
        if !execution.is_active() {
            return Err(NodeSubmitRejection::AttemptNotCurrent);
        }
        Ok(NodeSubmitTarget {
            definition_id: execution.definition_id.clone(),
            node_name: execution.node_name.clone(),
            session_id: self.connected_session(node_execution_id).map(str::to_owned),
            attempt: execution.attempt,
        })
    }

    /// NodeExecution `node_execution_id` への Submit を受け付けるかを確かめ、受け付ける対象を返す。
    ///
    /// 実行木が進んでいないとき、attempt が今のものでないときは `WorkflowError::InvalidState`、
    /// NodeExecution が無いときは `WorkflowError::Validation` で失敗する。
    pub fn submit_target(
        &self,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<NodeSubmitTarget, crate::domain::workflow::WorkflowError> {
        use crate::domain::workflow::WorkflowError;
        self.admit_node_submit(node_execution_id)
            .map_err(|rejection| match rejection {
                NodeSubmitRejection::ExecutionNotActive => WorkflowError::invalid_state(format!(
                    "execution {} is not accepting node submit (state: {})",
                    self.id,
                    self.state().as_str()
                )),
                NodeSubmitRejection::NodeExecutionNotFound => WorkflowError::validation(format!(
                    "node execution '{node_execution_id}' was not found in execution '{}'",
                    self.id
                )),
                NodeSubmitRejection::AttemptNotCurrent => WorkflowError::invalid_state(format!(
                    "active node execution '{node_execution_id}' was not found"
                )),
            })
    }

    pub fn decide_node_completion_handshake(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> NodeCompletionHandshakeDecision {
        let Some(execution) = self
            .runtime
            .node_executions
            .iter()
            .find(|execution| execution.id == node_execution_id)
        else {
            return NodeCompletionHandshakeDecision::NotApplicable;
        };
        if execution.superseded_by.is_some() {
            return NodeCompletionHandshakeDecision::NotApplicable;
        }
        match execution.status {
            RuntimeNodeExecutionStatus::WaitingApproval | RuntimeNodeExecutionStatus::Completed => {
                return NodeCompletionHandshakeDecision::AlreadySettled;
            }
            RuntimeNodeExecutionStatus::Running => {}
        }
        if !execution.completion_signals.is_ready() {
            return NodeCompletionHandshakeDecision::AwaitingSignal;
        }
        if self.runtime.workflow.is_none()
            && self.runtime.launched_as == ExecutionTreeLaunch::Session
            && execution.kind == NodeKindName::Session
        {
            return NodeCompletionHandshakeDecision::CompleteAuto;
        }
        match self
            .node_definition(&execution.definition_id)
            .filter(|node| node.is_session())
            .map(|_| workflow_transition::decide_completion_disposition(execution.placement))
        {
            Some(workflow_transition::CompletionDisposition::Complete) => {
                NodeCompletionHandshakeDecision::CompleteAuto
            }
            Some(workflow_transition::CompletionDisposition::RequestApproval) => {
                NodeCompletionHandshakeDecision::RequestApproval
            }
            None => NodeCompletionHandshakeDecision::NotApplicable,
        }
    }

    fn apply_node_completion_handshake(
        &mut self,
        node_execution_id: &NodeExecutionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
    ) -> Result<AppliedNodeCompletionHandshake, crate::domain::workflow::WorkflowError> {
        match self.decide_node_completion_handshake(node_execution_id) {
            NodeCompletionHandshakeDecision::AwaitingSignal
            | NodeCompletionHandshakeDecision::AlreadySettled => {
                Ok(AppliedNodeCompletionHandshake {
                    advance: None,
                    facts: Vec::new(),
                    completed: false,
                })
            }
            NodeCompletionHandshakeDecision::NotApplicable => Err(
                crate::domain::workflow::WorkflowError::invalid_state(format!(
                    "node execution '{node_execution_id}' cannot settle its completion handshake"
                )),
            ),
            NodeCompletionHandshakeDecision::RequestApproval => {
                let node = self
                    .node_execution(node_execution_id)
                    .cloned()
                    .ok_or_else(|| {
                        crate::domain::workflow::WorkflowError::invalid_state(format!(
                            "node execution '{node_execution_id}' disappeared"
                        ))
                    })?;
                if self.mark_node_waiting_approval(node_execution_id, timestamp)
                    != TransitionOutcome::Applied
                {
                    return Err(crate::domain::workflow::WorkflowError::invalid_state(
                        format!("node execution '{node_execution_id}' cannot wait for Approval"),
                    ));
                }
                Ok(AppliedNodeCompletionHandshake {
                    advance: None,
                    facts: self.settled_leaf_facts(&node.id, None, timestamp),
                    completed: false,
                })
            }
            NodeCompletionHandshakeDecision::CompleteAuto => {
                let mut facts = Vec::new();
                let mut starts = Vec::new();
                self.apply_leaf_completion(
                    node_execution_id,
                    &mut AdvanceEffects::Live {
                        new_id,
                        new_definition_id,
                        facts: &mut facts,
                        starts: &mut starts,
                    },
                    timestamp,
                )?;
                Ok(AppliedNodeCompletionHandshake {
                    advance: Some(if starts.is_empty() {
                        ExecutionAdvanceDecision::Persist
                    } else {
                        ExecutionAdvanceDecision::StartNodes(starts)
                    }),
                    facts,
                    completed: true,
                })
            }
        }
    }

    /// Command の実行結果を受け付け、NodeExecution を完了させて実行木を前進させる。
    ///
    /// `approval: true` を書いた要素の呼び出しは、完了させずに承認待ちにする
    /// （`workflow_transition::decide_completion_disposition`）。
    /// 記録する事実は、成果の事実（`ArtifactProduced`）を先頭に、承認待ちなら葉の決着の事実、
    /// 完了なら前進に伴う事実が続く。
    #[allow(clippy::too_many_arguments)]
    pub fn apply_command_output(
        &mut self,
        node_execution_id: &NodeExecutionId,
        result_summary: String,
        artifact: WorkflowValue,
        contract: Option<String>,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
    ) -> Result<AppliedCommandOutput, CommandOutputRejection> {
        let requires_approval = self
            .node_execution(node_execution_id)
            .map(|node| workflow_transition::decide_completion_disposition(node.placement))
            == Some(workflow_transition::CompletionDisposition::RequestApproval);
        let _ = self.record_pending_result(
            node_execution_id,
            Some(result_summary.clone()),
            Some(artifact.clone()),
            contract.clone(),
            None,
            timestamp,
        );
        let mut facts = vec![self
            .node_fact(
                node_execution_id,
                NodeFact::ArtifactProduced(crate::domain::workflow::ArtifactProducedFact {
                    contract,
                    value: artifact,
                    request_id: None,
                }),
                timestamp,
            )
            .map_err(CommandOutputRejection::Workflow)?];
        if requires_approval {
            if self.mark_node_waiting_approval(node_execution_id, timestamp)
                != TransitionOutcome::Applied
            {
                return Err(CommandOutputRejection::CannotWaitForApproval {
                    node_execution_id: node_execution_id.clone(),
                });
            }
            facts.extend(self.settled_leaf_facts(
                node_execution_id,
                Some(result_summary),
                timestamp,
            ));
            return Ok(AppliedCommandOutput {
                advance: None,
                facts,
            });
        }
        let mut starts = Vec::new();
        self.apply_leaf_completion(
            node_execution_id,
            &mut AdvanceEffects::Live {
                new_id,
                new_definition_id,
                facts: &mut facts,
                starts: &mut starts,
            },
            timestamp,
        )
        .map_err(CommandOutputRejection::Workflow)?;
        self.runtime.updated_at = timestamp;
        Ok(AppliedCommandOutput {
            advance: Some(if starts.is_empty() {
                ExecutionAdvanceDecision::Persist
            } else {
                ExecutionAdvanceDecision::StartNodes(starts)
            }),
            facts,
        })
    }

    /// fold: 完了二信号の充足から session leaf の決着を導出する。
    ///
    /// 完了規則（Submit + Stop 揃いで完了・`approval: true` は human
    /// 承認まで完了しない）は live 経路と共有する
    /// `decide_node_completion_handshake` だけが知る。前進（次 leaf の起動）は
    /// 事実列自身が started として語るため行わない。
    pub fn derive_session_settlement(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> Result<(), String> {
        match self.decide_node_completion_handshake(node_execution_id) {
            NodeCompletionHandshakeDecision::AwaitingSignal
            | NodeCompletionHandshakeDecision::AlreadySettled
            | NodeCompletionHandshakeDecision::NotApplicable => Ok(()),
            NodeCompletionHandshakeDecision::RequestApproval => {
                let _ = self.mark_node_waiting_approval(node_execution_id, timestamp);
                Ok(())
            }
            NodeCompletionHandshakeDecision::CompleteAuto => self
                .apply_leaf_completion(node_execution_id, &mut AdvanceEffects::Derive, timestamp)
                .map_err(|error| error.to_string()),
        }
    }

    /// fold: leaf 完了の導出（command の exit 0 等）。決着済みへの遅延事実は
    /// 何もしない。
    pub fn derive_leaf_completed(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> Result<(), String> {
        if self.runtime.workflow.is_none()
            && self.runtime.launched_as == ExecutionTreeLaunch::Workflow
        {
            return Ok(());
        }
        if !self
            .node_execution(node_execution_id)
            .is_some_and(|node| node.is_active())
        {
            return Ok(());
        }
        self.apply_leaf_completion(node_execution_id, &mut AdvanceEffects::Derive, timestamp)
            .map_err(|error| error.to_string())
    }

    /// fold: human 承認による完了の導出。
    pub fn derive_approval_completion(
        &mut self,
        node_execution_id: &NodeExecutionId,
        timestamp: f64,
    ) -> Result<(), String> {
        let Some(target) = self.node_execution(node_execution_id).cloned() else {
            return Ok(());
        };
        if self.runtime.workflow.is_none() {
            if let Some(node) = self
                .runtime
                .node_executions
                .iter_mut()
                .find(|node| node.id == node_execution_id)
            {
                node.status
                    .apply_approval(&mut node.completed_at, false, timestamp);
            }
            self.runtime.updated_at = timestamp;
            return Ok(());
        }
        if !target.status.accepts_approval(true) {
            return Ok(());
        }
        match target.kind {
            NodeKindName::Command | NodeKindName::Session => self
                .apply_leaf_completion(node_execution_id, &mut AdvanceEffects::Derive, timestamp)
                .map_err(|error| error.to_string()),
            NodeKindName::Sequence | NodeKindName::Fanout => self
                .complete_scope(
                    node_execution_id,
                    true,
                    &mut AdvanceEffects::Derive,
                    timestamp,
                )
                .map_err(|error| error.to_string()),
        }
    }

    /// reconciliation: 導出状態から「まだ実行していない前進」を検出する。
    ///
    /// 前進の実行と事実の追記の間でプロセスが落ちた場合、fold の導出は
    /// 「進むべきなのにアクティブな子が居ないスコープ」を残す。このメソッドは
    /// その差分を列挙し、engine の冪等 reconciliation ループが
    /// `apply_pending_advance` で実行する。
    ///
    /// sequence のカーソルが指す子は、定義の ID で NodeExecution と突き合わせる。
    fn derive_pending_advances(&self) -> Vec<PendingAdvance> {
        if !self.is_active() {
            return Vec::new();
        }
        let mut pending = Vec::new();
        for scope in &self.runtime.scopes {
            let scope_id = &scope.node_execution_id;
            let Some(scope_node) = self.node_execution(scope_id) else {
                continue;
            };
            // 承認待ちの合成子は human の行動待ち。決着済みスコープは対象外。
            if scope_node.status != RuntimeNodeExecutionStatus::Running {
                continue;
            }
            let has_active_child = match &scope.kind {
                ScopeRuntimeKind::Sequence(sequence) => self
                    .runtime
                    .node_executions
                    .iter()
                    .filter(|node| {
                        node.parent
                            .as_ref()
                            .is_some_and(|parent| parent.parent_id == *scope_id)
                            && sequence.current_child.as_ref() == Some(&node.definition_id)
                    })
                    .max_by_key(|node| node.attempt)
                    .is_some_and(|node| node.is_active()),
                ScopeRuntimeKind::Fanout(_) => self.runtime.node_executions.iter().any(|node| {
                    node.parent
                        .as_ref()
                        .is_some_and(|parent| parent.parent_id == *scope_id)
                        && node.is_active()
                }),
            };
            if has_active_child && matches!(scope.kind, ScopeRuntimeKind::Sequence(_)) {
                continue;
            }
            match &scope.kind {
                ScopeRuntimeKind::Sequence(sequence) => match &sequence.current_child {
                    None => pending.push(PendingAdvance::StartEntry {
                        scope_id: scope_id.clone(),
                    }),
                    Some(child) => {
                        let latest_settled = self
                            .runtime
                            .node_executions
                            .iter()
                            .filter(|node| {
                                node.definition_id == *child
                                    && node
                                        .parent
                                        .as_ref()
                                        .is_some_and(|parent| parent.parent_id == *scope_id)
                            })
                            .max_by_key(|node| node.attempt)
                            .map(|node| node.status);
                        // 完了済みの子からの前進だけが未実行の行動。
                        if latest_settled == Some(RuntimeNodeExecutionStatus::Completed) {
                            pending.push(PendingAdvance::AfterChild {
                                scope_id: scope_id.clone(),
                                child: child.clone(),
                            });
                        }
                    }
                },
                ScopeRuntimeKind::Fanout(fanout) => {
                    // 展開途中（宣言された座標より slot が少ない）は展開の続き。
                    // 全 slot 決着で未完のケースは fold が畳んでいるため残らない
                    if self
                        .node_definition(&scope.definition_id)
                        .and_then(|node| node.fanout())
                        .is_none()
                    {
                        continue;
                    }
                    let expected = fanout
                        .expansion
                        .as_ref()
                        .map(crate::domain::workflow::FanoutExpansion::slot_count);
                    if expected.is_none_or(|expected| fanout.children.len() < expected)
                        || fanout.children.is_empty()
                    {
                        pending.push(PendingAdvance::ExpandFanout {
                            scope_id: scope_id.clone(),
                        });
                    }
                }
            }
        }
        pending
    }

    /// reconciliation: 検出された未実行の前進を live 経路と同じ機構で実行する。
    /// 返り値の facts は記録する事実、starts は Node 起動要求。
    ///
    /// sequence の実効 entry は、スコープの合成子の定義が ID で指す定義である。
    fn apply_pending_advance(
        &mut self,
        advance: &PendingAdvance,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
    ) -> Result<AppliedAdvance, crate::domain::workflow::WorkflowError> {
        let mut facts = Vec::new();
        let mut starts = Vec::new();
        match advance {
            PendingAdvance::AfterChild { scope_id, child } => {
                self.advance_scope_after_child(
                    scope_id,
                    child,
                    &mut AdvanceEffects::Live {
                        new_id,
                        new_definition_id,
                        facts: &mut facts,
                        starts: &mut starts,
                    },
                    timestamp,
                )?;
            }
            PendingAdvance::StartEntry { scope_id } => {
                let entry_child = self
                    .scope(scope_id)
                    .and_then(|scope| self.node_definition(&scope.definition_id))
                    .and_then(|node| node.sequence())
                    .and_then(|seq| seq.first())
                    .map(|child| child.node.clone())
                    .ok_or_else(|| {
                        crate::domain::workflow::WorkflowError::invalid_state(format!(
                            "sequence scope '{scope_id}' has no effective entry"
                        ))
                    })?;
                self.start_node_instance(
                    Some(scope_id),
                    &entry_child,
                    new_id,
                    new_definition_id,
                    timestamp,
                    &mut facts,
                    &mut starts,
                )?;
            }
            PendingAdvance::ExpandFanout { scope_id } => {
                self.expand_fanout_scope(
                    scope_id,
                    new_id,
                    new_definition_id,
                    timestamp,
                    &mut facts,
                    &mut starts,
                )?;
            }
        }
        self.runtime.updated_at = timestamp;
        Ok(AppliedAdvance {
            decision: if starts.is_empty() {
                ExecutionAdvanceDecision::Persist
            } else {
                ExecutionAdvanceDecision::StartNodes(starts)
            },
            facts,
        })
    }

    /// replay: NodeStarted の適用。インスタンスを生やし、スコープを再構築する。
    ///
    /// 合成子ならスコープを push（パラメータは開始時点のスコープ状態から
    /// 決定論的に再束縛）、子なら親スコープのカーソル・カウント・slot を進める。
    /// NodeExecution は、開始の事実が記録した会話と worktree の始まり方（`inheritance`）で作る。
    /// worktree を定義から決め直さないので、記録した作業場所は、定義や repository の root が
    /// 読めなくても復元できる。
    /// NodeExecution が持つ呼び出しの扱い（`RuntimeNodeExecution::placement`）は、親の定義の要素から引く
    /// （[`Self::placement_under`]）。事実には無い。
    /// 記録した値が、その扱いの会話を引き継ぐ範囲と `isolated` に合うかは、表示名と種別と同じく、定義があるときに
    /// 確かめる（[`ConversationInheritance::conforms_to`]）。
    /// 後を継ぐ相手は、ここでは決め直さず、確かめ直しもしない。相手を決めるのは NodeExecution を
    /// 始める操作（`push_started_node`）だけで、開始の事実はその結果を記録したものである。
    /// Artifact を導く部分の集約には、相手の NodeExecution が無いこともある。
    /// 相手の Session を引き継いでよいかは、引き継ぎを記録する操作（[`Self::attach_inherited_session`]）が
    /// 決める。引き継ぎの事実の再生（[`Self::replay_session_connection`]）は、その操作を通さず、
    /// 事実が記録した相手が、その Session をいま使っている NodeExecution であることだけを確かめる
    /// （`SessionConnections::inherit`）。
    pub(crate) fn replay_started_fact(
        &mut self,
        meta: &crate::domain::workflow::NodeFactMeta,
        started: &crate::domain::workflow::StartedFact,
        timestamp: f64,
    ) -> Result<(), String> {
        self.replay_node_started(
            &meta.node_execution_id,
            &started.definition_id,
            &meta.node_name,
            meta.kind,
            meta.attempt,
            started.parent.clone(),
            started.inheritance.clone(),
            None,
            timestamp,
        )
    }

    /// replay: `items` のある Fanout の実行が作った item ごとの定義を適用する。
    ///
    /// `ResolvedWorkflowDefinition::with_restored_item_definitions` で、記録から item ごとの
    /// 定義を作り直して加えた定義を作り、実行木の定義をそれに替える。
    ///
    /// 記録が指す元の定義が無いときは、`with_restored_item_definitions` の失敗をそのまま返す。
    /// 実行木に定義が無いとき、`node_execution_id` の Fanout スコープが無いときは
    /// `WorkflowError::InvalidState` で失敗する。
    pub fn replay_item_definitions_created(
        &mut self,
        node_execution_id: &NodeExecutionId,
        definitions: &[ItemDefinitionRecord],
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let fanout = self
            .scope(node_execution_id)
            .and_then(ScopeRuntime::fanout)
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state("fanout scope not found")
            })?;
        let empty = fanout
            .expansion
            .as_ref()
            .is_some_and(|expansion| expansion.slot_count() == 0);
        self.runtime.workflow = Some(
            self.workflow_definition()?
                .with_restored_item_definitions(definitions)?,
        );
        if empty {
            self.replay_empty_fanout(node_execution_id, EmptyFanoutFact::ItemDefinitionsCreated)?;
        }
        Ok(())
    }

    fn replay_empty_fanout(
        &mut self,
        id: &NodeExecutionId,
        fact: EmptyFanoutFact,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let EmptyFanoutFact::Started { parallel_ancestor } = fact else {
            self.pending_empty_fanout = Some(id.clone());
            return self
                .derive_pending_empty_fanout(None)
                .map_err(crate::domain::workflow::WorkflowError::CorruptStoredState);
        };
        let scope = self.scope(id).expect("fanout scope was just created");
        let isolated = self
            .node_execution(id)
            .is_some_and(|node| node.placement.options.isolated)
            && self
                .node_definition(&scope.definition_id)
                .is_some_and(ResolvedNodeDefinition::is_dynamic_fanout);
        if isolated
            && (parallel_ancestor
                || std::iter::successors(scope.parent_scope_id.as_ref(), |parent| {
                    self.scope(parent)?.parent_scope_id.as_ref()
                })
                .any(|parent| self.scope(parent).and_then(ScopeRuntime::fanout).is_some()))
        {
            return Ok(());
        }
        self.pending_empty_fanout = Some(id.clone());
        Ok(())
    }

    /// replay: 定義 `definition_id` の NodeExecution の開始を適用する。
    ///
    /// `node_name` は記録の表示名である。定義が読めるときは、NodeExecution の表示名に定義の表示名を使う。
    /// `inheritance` は、開始の事実が記録した会話と worktree の始まり方である。
    /// `root_placement` は、`artifact_replay::ReplayedNodeStart::root_placement` に渡す値である。
    /// 開始の事実の再生（[`Self::replay_started_fact`]）は None を、Artifact を導く葉の再生は、その葉の
    /// 呼び出しの扱いを渡す。
    /// 開始の事実の再生と、Artifact を導く葉の再生だけが使う。
    #[allow(clippy::too_many_arguments)]
    pub(in crate::domain::workflow) fn replay_node_started(
        &mut self,
        node_execution_id: &NodeExecutionId,
        definition_id: &NodeDefinitionId,
        node_name: &str,
        kind: NodeKindName,
        attempt: u32,
        parent: Option<ExecutionParentRef>,
        inheritance: ConversationInheritance,
        root_placement: Option<crate::domain::workflow::CallPlacement>,
        timestamp: f64,
    ) -> Result<(), String> {
        self.replay_node_start(
            artifact_replay::ReplayedNodeStart {
                node_execution_id,
                definition_id,
                node_name,
                kind,
                attempt,
                parent,
                inheritance,
                root_placement,
                timestamp,
            },
            artifact_replay::ReplayScope::Recorded,
        )
    }

    fn replay_node_start(
        &mut self,
        start: artifact_replay::ReplayedNodeStart<'_>,
        replay_scope: artifact_replay::ReplayScope,
    ) -> Result<(), String> {
        let artifact_replay::ReplayedNodeStart {
            node_execution_id,
            definition_id,
            node_name,
            kind,
            attempt,
            parent,
            inheritance,
            root_placement,
            timestamp,
        } = start;
        let node = self.node_definition(definition_id).cloned();
        let placement =
            root_placement.or_else(|| self.placement_under(parent.as_ref(), definition_id));
        if self.runtime.repository_root.is_none()
            && inheritance.own_worktree().is_some()
            && placement.is_some_and(|placement| placement.options.isolated)
        {
            return Err("isolated worktree requires a repository root".into());
        }
        if self.runtime.workflow.is_some()
            && node.as_ref().is_none_or(|node| node.kind_name() != kind)
        {
            return Err(format!(
                "Node definition '{node_name}' does not match the recorded kind"
            ));
        }
        // 直前の NodeRetryRequested に対応する restart の start か。
        let retry_predecessor = crate::domain::workflow::services::history::consume_restart(
            &mut self.pending_restart,
            definition_id,
            parent.as_ref().map(|parent| &parent.parent_id),
        );
        // 親スコープの進行を再現する。
        if let Some(parent_ref) = parent.as_ref().filter(|_| node.is_some()) {
            let scope_id = parent_ref.parent_id.clone();
            let slot_item = parent_ref
                .fanout_slot()
                .and_then(|slot| self.fanout_slot_item(&scope_id, slot));
            // retry の replay で旧 slot を差し替えるため、slot の展開座標を
            // node_executions の親参照から引けるようにしておく。
            let slot_coordinates: HashMap<NodeExecutionId, crate::domain::workflow::FanoutSlot> =
                self.runtime
                    .node_executions
                    .iter()
                    .filter_map(|execution| {
                        let parent = execution.parent.as_ref()?;
                        if parent.parent_id != scope_id {
                            return None;
                        }
                        Some((execution.id.clone(), parent.fanout_slot()?))
                    })
                    .collect();
            let contract = node
                .as_ref()
                .and_then(|node| node.artifact().map(str::to_owned));
            let scope = self
                .scope_mut(&scope_id)
                .ok_or_else(|| format!("parent scope '{scope_id}' is not active"))?;
            match (&mut scope.kind, parent_ref.fanout_slot()) {
                (ScopeRuntimeKind::Sequence(sequence), _) => {
                    sequence.replay_child_start(definition_id, attempt);
                }
                (ScopeRuntimeKind::Fanout(fanout), slot_ref) => {
                    // retry の replay では同じ展開座標の旧 slot を新しい attempt へ
                    // 差し替える。
                    let existing = slot_ref.and_then(|slot_ref| {
                        fanout.children.iter_mut().find(|slot| {
                            slot.node_execution_id != node_execution_id
                                && slot.state != FanoutChildRuntimeState::Completed
                                && slot_coordinates.get(&slot.node_execution_id) == Some(&slot_ref)
                        })
                    });
                    match existing {
                        Some(slot) => {
                            slot.node_execution_id = node_execution_id.clone();
                            slot.state = FanoutChildRuntimeState::Running;
                            slot.result = None;
                            slot.artifact = None;
                            slot.token_usage = TokenUsage::default();
                            slot.attempt = attempt;
                            slot.completed_at = None;
                        }
                        None => {
                            fanout.children.push(FanoutChildRuntime {
                                node_execution_id: node_execution_id.clone(),
                                definition_id: definition_id.clone(),
                                state: FanoutChildRuntimeState::Running,
                                result: None,
                                artifact: None,
                                contract,
                                token_usage: TokenUsage::default(),
                                attempt,
                                completed_at: None,
                                item: slot_item,
                            });
                        }
                    }
                }
            }
        }
        self.begin_node_attempt(
            definition_id.clone(),
            node.as_ref()
                .map_or(node_name, |node| node.name.as_str())
                .to_string(),
            kind,
            attempt,
            parent.clone(),
            node_execution_id.clone(),
            inheritance,
            placement,
            timestamp,
        )
        .map_err(|reason| format!("node_started was rejected: {reason:?}"))?;
        if let Some(predecessor) = retry_predecessor {
            self.supersede_node_execution(&predecessor, node_execution_id, timestamp);
        }
        // 合成子ならスコープを生やす。
        if node
            .as_ref()
            .is_some_and(|definition| definition.is_composite())
            && !matches!(replay_scope, artifact_replay::ReplayScope::ArtifactChild)
        {
            let parent_scope_id = parent.as_ref().map(|parent| parent.parent_id.clone());
            let slot_item = parent
                .as_ref()
                .and_then(|parent| parent.fanout_slot())
                .and_then(|slot| {
                    parent_scope_id
                        .as_ref()
                        .and_then(|scope_id| self.fanout_slot_item(scope_id, slot))
                });
            let (parameters, parallel_ancestor) = match replay_scope {
                artifact_replay::ReplayScope::ArtifactRoot(parameters, parallel) => {
                    (parameters, parallel)
                }
                _ => (
                    node.as_ref()
                        .map(|node| {
                            self.resolve_child_bindings(
                                parent_scope_id.as_ref(),
                                node,
                                parent.as_ref().and_then(ExecutionParentRef::fanout_slot),
                                slot_item.as_ref(),
                            )
                        })
                        .unwrap_or_default(),
                    false,
                ),
            };
            let scope_kind = match kind {
                NodeKindName::Sequence => {
                    ScopeRuntimeKind::Sequence(SequenceScopeRuntime::default())
                }
                NodeKindName::Fanout => ScopeRuntimeKind::Fanout(FanoutScopeRuntime::default()),
                _ => unreachable!("composite kinds are sequence and fanout"),
            };
            self.runtime.scopes.push(ScopeRuntime {
                node_execution_id: node_execution_id.clone(),
                definition_id: definition_id.clone(),
                parent_scope_id,
                parameters,
                kind: scope_kind,
            });
            if kind == NodeKindName::Fanout {
                // 子ごとの動く回数を、開始時点のスコープの input の値から決め直して持つ。
                let scope = self
                    .scope(node_execution_id)
                    .expect("the fanout scope was just pushed");
                let spec = node
                    .as_ref()
                    .and_then(|node| node.fanout())
                    .ok_or_else(|| format!("node '{node_name}' is not a fanout"))?;
                let expansion =
                    crate::domain::workflow::FanoutExpansion::resolve(spec, &scope.parameters)
                        .map_err(|error| error.to_string())?;
                if expansion.slot_count() == 0 {
                    self.replay_empty_fanout(
                        node_execution_id,
                        EmptyFanoutFact::Started { parallel_ancestor },
                    )
                    .map_err(|error| error.to_string())?;
                }
                if let Some(fanout) = self
                    .scope_mut(node_execution_id)
                    .and_then(ScopeRuntime::fanout_mut)
                {
                    fanout.expansion = Some(expansion);
                }
            }
        }
        self.runtime.updated_at = timestamp;
        Ok(())
    }

    /// 全スコープの Artifact をフラットな node 名マップへ導出する
    /// （CLI の `output get` と表示のための互換 read。並走で同名が重なる場合は
    /// 後に開始されたスコープの値が勝つ）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn flattened_artifacts(&self) -> HashMap<String, RuntimeArtifact> {
        let mut artifacts = HashMap::new();
        for scope in &self.runtime.scopes {
            if let Some(sequence) = scope.sequence() {
                for (id, artifact) in &sequence.artifacts {
                    if let Some(node) = self.node_definition(id) {
                        artifacts.insert(node.name.clone(), artifact.clone());
                    }
                }
            }
        }
        // 完了済み合成子・単独 leaf の成果も node_executions から補完する。
        for execution in &self.runtime.node_executions {
            if execution.completed_with_result() {
                if let Some(value) = &execution.artifact {
                    artifacts
                        .entry(execution.node_name.clone())
                        .or_insert_with(|| RuntimeArtifact {
                            definition_id: execution.definition_id.clone(),
                            attempt: execution.attempt,
                            session_id: self.connected_session(&execution.id).map(str::to_owned),
                            result: None,
                            artifact: Some(value.clone()),
                            contract: None,
                            token_usage: execution.token_usage.clone(),
                            completed_at: execution.completed_at.unwrap_or(self.runtime.updated_at),
                        });
                }
            }
        }
        artifacts
    }

    /// サーバが進める実行木か。
    ///
    /// 読み込めて、完了しておらず、アーカイブされていない実行木だけが進む。
    /// 進まない実行木は、提出、承認、Retry、Resume による再実行、Node の開始を受け付けない。
    /// アーカイブされた実行木は、復元するとまた進む。
    ///
    /// 事実の再生でも同じ判定を使う。アーカイブ中に記録された事実は、実行木を進めない。
    pub fn is_active(&self) -> bool {
        matches!(self.state, RuntimeExecutionState::Running) && !self.is_archived()
    }

    fn is_archived(&self) -> bool {
        self.archive.is_some()
    }

    /// `node_execution_id` の Node のプロセスを起動してよいか。
    /// 進まない実行木では、どの Node も起動しない。
    pub fn can_start_node_process(&self, node_execution_id: &NodeExecutionId) -> bool {
        self.is_active() && self.is_unstarted_leaf(node_execution_id)
    }

    /// NodeExecution `node_execution_id` が、process を起動しておらず、Session も接続していない葉か。
    pub(super) fn is_unstarted_leaf(&self, node_execution_id: &NodeExecutionId) -> bool {
        self.connected_session(node_execution_id).is_none()
            && self
                .node_execution(node_execution_id)
                .is_some_and(RuntimeNodeExecution::can_start_process)
    }

    /// 読み込めない実行木なら、その理由。
    pub fn unreadable_reason(&self) -> Option<&crate::domain::workflow::UnreadableReason> {
        match &self.state {
            RuntimeExecutionState::Unreadable(reason) => Some(reason),
            _ => None,
        }
    }

    /// 記録された事実をすべて読み戻せた実行木か確かめる。進める操作の前に使う。
    ///
    /// 読み込めない理由が `UnknownFactType`、`FactShapeMismatch`、`DefinitionUnreadable` の
    /// 実行木は、その理由を文言に持つ `WorkflowError::CorruptStoredState` で失敗する。
    /// 理由が `StateUnderivable` の実行木と、読み込めた実行木は成功する。
    pub fn ensure_facts_readable(&self) -> Result<(), crate::domain::workflow::WorkflowError> {
        use crate::domain::workflow::UnreadableReason;
        let message = match self.unreadable_reason() {
            None | Some(UnreadableReason::StateUnderivable) => return Ok(()),
            Some(UnreadableReason::UnknownFactType { fact_type }) => {
                format!("unknown fact type '{fact_type}'")
            }
            Some(UnreadableReason::FactShapeMismatch { fact_type }) => {
                format!("fact '{fact_type}' does not match the current shape")
            }
            Some(UnreadableReason::DefinitionUnreadable { fact_type }) => {
                format!("workflow definition in fact '{fact_type}' is unreadable")
            }
        };
        Err(crate::domain::workflow::WorkflowError::CorruptStoredState(
            format!("execution '{}' is unreadable: {message}", self.id),
        ))
    }

    pub fn complete(&mut self) -> TransitionOutcome {
        match &self.state {
            RuntimeExecutionState::Running => {
                self.state = RuntimeExecutionState::Completed;

                TransitionOutcome::Applied
            }
            RuntimeExecutionState::Completed => TransitionOutcome::AlreadyApplied,
            _ => TransitionOutcome::NotApplicable,
        }
    }

    /// Applies one durable lifecycle event through the same transition methods
    /// used by live execution.
    pub fn replay_started(&mut self) -> ReplayOutcome {
        match &self.state {
            RuntimeExecutionState::Running => ReplayOutcome::AlreadyApplied,
            _ => ReplayOutcome::Rejected(TransitionRejection::NotActive),
        }
    }
}

#[cfg(test)]
#[path = "mod_test.rs"]
pub(crate) mod mod_tests;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_helpers;
