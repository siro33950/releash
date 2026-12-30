use crate::domain::agent_session::{AgentSessionActivity, SessionActivity};
use crate::domain::workflow::{
    ExecutionParentRef, ExecutionStatus, NodeCompletionSignalState, NodeExecutionStatus,
    NodeKindName, NodeProcessPresence, NodeSessionUse,
};

/// Canonical identity used to partition a Workspace query.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkspaceIdentity(String);

impl WorkspaceIdentity {
    pub fn new(value: impl AsRef<str>) -> Self {
        Self(crate::domain::git::normalize_repo_path(value.as_ref()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceNodeKind {
    Workflow,
    Fanout,
    /// 部品 sequence の実行インスタンス（実行木の branch）。
    Sequence,
    WorkflowSession,
    WorkflowCommand,
}

impl From<NodeKindName> for WorkspaceNodeKind {
    fn from(kind: NodeKindName) -> Self {
        match kind {
            NodeKindName::Session => Self::WorkflowSession,
            NodeKindName::Command => Self::WorkflowCommand,
            NodeKindName::Fanout => Self::Fanout,
            NodeKindName::Sequence => Self::Sequence,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceNodeStatus {
    Running,
    Waiting,
    Completed,
}

impl From<crate::domain::workflow::NodeExecutionStatus> for WorkspaceNodeStatus {
    fn from(status: crate::domain::workflow::NodeExecutionStatus) -> Self {
        use crate::domain::workflow::NodeExecutionStatus as S;
        match status {
            S::Running => Self::Running,
            S::WaitingApproval => Self::Waiting,
            S::Completed => Self::Completed,
        }
    }
}

impl WorkspaceNodeStatus {
    pub fn can_approve(self) -> bool {
        self == Self::Waiting
    }

    pub fn as_public_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Completed => "completed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceNodeStatusClassification {
    Active,
    Attention,
    Idle,
}

impl WorkspaceNodeStatusClassification {
    /// 複数の状態から最も優先する状態を決める。空の場合は Idle とする。
    pub fn aggregate(_statuses: impl IntoIterator<Item = Self>) -> Self {
        _statuses.into_iter().fold(Self::Idle, Self::most_severe)
    }

    pub fn with_read_failure(self, failed: bool) -> Self {
        if failed {
            Self::Attention
        } else {
            self
        }
    }

    pub fn as_public_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Attention => "attention",
            Self::Idle => "idle",
        }
    }

    pub(super) fn most_severe(self, other: Self) -> Self {
        if self.severity() >= other.severity() {
            self
        } else {
            other
        }
    }

    fn severity(self) -> u8 {
        match self {
            Self::Attention => 3,
            Self::Active => 2,
            Self::Idle => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceCommandResult {
    pub exit_code: i64,
    pub duration: u64,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceTreeNode {
    pub worktree: Option<crate::domain::workflow::IsolatedWorktree>,
    pub id: String,
    pub parent_id: Option<String>,
    pub sibling_order: u64,
    pub kind: WorkspaceNodeKind,
    pub title: String,
    pub status: WorkspaceNodeStatus,
    pub process_presence: NodeProcessPresence,
    pub status_classification: WorkspaceNodeStatusClassification,
    pub background_failure: bool,
    /// Session の活動と、会話を再開してからその活動を観測したか。Session の行だけが持つ。
    pub activity: Option<SessionActivity>,
    pub error_reason: Option<String>,
    pub updated_at_bits: u64,
    pub execution_id: Option<String>,
    pub node_execution_id: Option<String>,
    pub node_name: Option<String>,
    pub attempt: Option<u32>,
    pub retry_predecessor_id: Option<String>,
    pub past_attempt_ids: Vec<String>,
    pub is_retry_history: bool,
    pub completion_signals: NodeCompletionSignalState,
    pub has_artifact: bool,
    /// 行の NodeExecution と、その NodeExecution が接続した Session の関わり。
    ///
    /// 行が Terminal、Session が出す表示状態、利用者が Session に付けた名前、名前を付ける操作を持つのは、
    /// `Current` のときだけである。Session の行でなければ `NotConnected` である。
    pub session: NodeSessionUse,
    pub model: Option<String>,
    pub provider: Option<crate::domain::provider_lifecycle::ProviderKind>,
    pub can_rename: bool,
    pub can_approve: bool,
    pub can_retry: bool,
    /// 実行木のアーカイブが、プロセスを止めることになるか。
    ///
    /// 実行木を表す節だけが true になり得る。その実行木の Node のうち、
    /// `NodeProcessPresence::archive_stops_process` が true のものが 1 つでもあれば true。
    /// 画面は、true のときにアーカイブの確認を出す。
    pub archive_stops_process: bool,
    pub can_archive: bool,
    pub display_command: Option<String>,
    pub shell: Option<String>,
    pub cwd: Option<String>,
    pub command_result: Option<WorkspaceCommandResult>,
    /// Aggregate-only rule used for established fanout occurrence IDs.
    pub dynamic_fanout: bool,
}

pub(crate) fn node_failure_reason(
    reason: Option<&str>,
    command_result: Option<&WorkspaceCommandResult>,
) -> Option<String> {
    reason.map(str::to_string).or_else(|| {
        command_result
            .filter(|result| result.exit_code != 0)
            .map(|result| format!("Command exited with code {}", result.exit_code))
    })
}

impl WorkspaceTreeNode {
    pub fn failure_reason(&self) -> Option<String> {
        node_failure_reason(self.error_reason.as_deref(), self.command_result.as_ref())
    }

    pub fn updated_at(&self) -> f64 {
        f64::from_bits(self.updated_at_bits)
    }

    pub fn is_leaf(&self) -> bool {
        matches!(
            self.kind,
            WorkspaceNodeKind::WorkflowSession | WorkspaceNodeKind::WorkflowCommand
        )
    }

    pub fn is_standalone_session_root(&self) -> bool {
        self.kind == WorkspaceNodeKind::WorkflowSession
            && self.node_execution_id.is_some()
            && self.node_execution_id == self.execution_id
            && self.parent_id == self.execution_id
    }

    /// この行が、Session `session_id` をいま使っている、NodeExecution `node_execution_id` の行か。
    ///
    /// 行の `session` が `NodeSessionUse::Current(session_id)` で、行の NodeExecution が
    /// `node_execution_id` のときだけ真を返す。Session を引き継がれた行と、Session を接続していない行では
    /// 偽を返す。Session の ID から、会話を持つ行を引く照合は、ここだけが決める。
    pub fn uses_session(&self, session_id: &str, node_execution_id: &str) -> bool {
        self.session.current() == Some(session_id)
            && self.node_execution_id.as_deref() == Some(node_execution_id)
    }

    /// Session をいま使っていない Session の行が出す、活動と表示する名前。
    ///
    /// 活動は既定の値、表示する名前は Node の表示名 `node_name` である。Session を接続していない行と、
    /// Session を引き継がれた行は、どちらもこの値を出す。この値を決めるのは、ここだけである。
    /// [`Self::project_session`] は、この値を行に設定する。復元した行の検査は、行がこの値を持つかを比べる。
    /// 名前は借りて返す。行に設定する側だけが、所有する文字列を作る。
    pub(super) fn display_without_session(node_name: &str) -> (SessionActivity, &str) {
        (SessionActivity::default(), node_name)
    }

    /// Session の行に、NodeExecution と Session の関わり `session` と、いま使っている Session の状態を反映する。
    ///
    /// 行の `session`、`activity`、`title` を、ここだけが一緒に決める。
    /// `Current` では、`session` を `NodeSessionUse::Current` にし、活動を渡された値にし、表示する名前を
    /// `session_node_title` で決める。
    /// `NotConnected` と `HandedOver` では、`session` をその値にし、活動を既定の値にし、表示する名前を
    /// Node の表示名（`node_name`）にする。Session を引き継がれた行は、その Session の活動も、利用者が
    /// 付けた名前も持たない。
    /// Session の行でなければ、何も変えずに `WorkspaceTreeError::InvalidNode` で失敗する。
    pub(super) fn project_session(
        &mut self,
        session: WorkspaceNodeSessionProjection,
    ) -> Result<(), WorkspaceTreeError> {
        use WorkspaceNodeSessionProjection as Projection;
        if self.kind != WorkspaceNodeKind::WorkflowSession {
            return Err(WorkspaceTreeError::InvalidNode(self.id.clone()));
        }
        let name = self
            .node_name
            .as_deref()
            .ok_or_else(|| WorkspaceTreeError::InvalidNode(self.id.clone()))?;
        let (usage, activity, title) = match session {
            Projection::Current {
                session_id,
                activity,
                manual_name,
                provider_session_title,
            } => (
                NodeSessionUse::Current(session_id),
                activity,
                session_node_title(
                    manual_name,
                    provider_session_title,
                    name.to_owned(),
                    self.is_standalone_session_root(),
                ),
            ),
            Projection::NotConnected => {
                let (activity, title) = Self::display_without_session(name);
                (NodeSessionUse::NotConnected, activity, title.to_owned())
            }
            Projection::HandedOver => {
                let (activity, title) = Self::display_without_session(name);
                (NodeSessionUse::HandedOver, activity, title.to_owned())
            }
        };
        self.session = usage;
        self.activity = Some(activity);
        self.title = title;
        Ok(())
    }

    pub(super) fn classify_status(
        &self,
        children: impl IntoIterator<Item = WorkspaceNodeStatusClassification>,
    ) -> WorkspaceNodeStatusClassification {
        self.classification_input().classify(children)
    }

    pub(crate) fn classification_input(&self) -> WorkspaceNodeClassification {
        WorkspaceNodeClassification {
            id: self.id.clone(),
            parent_id: self.parent_id.clone(),
            execution_id: self.execution_id.clone(),
            node_execution_id: self.node_execution_id.clone(),
            kind: self.kind,
            status: self.status,
            process_presence: self.process_presence,
            background_failure: self.background_failure,
            activity: self.activity,
            session: self.session.clone(),
            completion_signals: self.completion_signals,
            hidden: self.is_retry_history,
        }
    }
}

/// Workspace に属する 1 本の実行木の状態。木の節ではなく、実行そのものの事実を持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceExecution {
    pub execution_id: String,
    pub launched_as: crate::domain::workflow::ExecutionTreeLaunch,
    pub worktree_path: String,
    pub workflow_name: String,
    pub status: ExecutionStatus,
    /// 実行木が読み込めない理由。`status` が `ExecutionStatus::Unreadable` のときだけ持つ。
    pub unreadable_reason: Option<crate::domain::workflow::UnreadableReason>,
    /// 最初の事実の時刻。1970 年からの秒。
    pub(crate) started_at: f64,
    pub(crate) updated_at: f64,
    pub archive: Option<crate::domain::workflow::ExecutionTreeArchiveRecord>,
    /// Session として起動した実行木の session。
    pub session: Option<crate::domain::agent_session::aggregates::AgentSession>,
}

/// Session の行に反映する、NodeExecution と Session の関わりと、いま使っている Session の状態。
///
/// Session の活動、利用者が付けた名前、provider が付けた題を持つのは、`Current` だけである。
/// Session を接続していない行と、Session を引き継がれた行に、Session の状態を渡す値は作れない。
/// 実行木の接続と Session の状態から作るのは、`FoldedExecutionTree::session_projection_of` である。
#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceNodeSessionProjection {
    /// NodeExecution は、Session を接続していない。
    NotConnected,
    /// NodeExecution は、接続した Session をいま使っている。
    Current {
        session_id: String,
        /// Session の活動と、会話を再開してからその活動を観測したか。
        activity: SessionActivity,
        /// 利用者が Session に付けた名前。
        manual_name: Option<String>,
        /// provider が付けた会話の題。
        provider_session_title: Option<String>,
    },
    /// NodeExecution が接続した Session を、別の NodeExecution が引き継いだ。
    HandedOver,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceStructureFact {
    WorkflowStarted {
        execution_id: String,
        workflow_name: String,
        worktree_path: String,
        timestamp: f64,
    },
    WorkflowSummaryProjected {
        execution_id: String,
        workflow_name: String,
        status: ExecutionStatus,
        updated_at: f64,
    },
    NodeStarted {
        execution_id: String,
        node_execution_id: String,
        node_name: String,
        kind: NodeKindName,
        attempt: u32,
        parent: Option<ExecutionParentRef>,
        /// `items` を Artifact から取る Fanout の定義を実行する Node か。
        /// Node が実行する定義を ID で引いて決める。
        dynamic_fanout: bool,
        timestamp: f64,
    },
    NodeRetryLinked {
        execution_id: String,
        node_execution_id: String,
        predecessor_node_execution_id: String,
    },
    /// Session の行に、NodeExecution と Session の関わりと、いま使っている Session の状態を反映する。
    /// 行への反映は `WorkspaceTreeNode::project_session` が決める。
    /// 時刻は運ばない。行の更新時刻は、`NodeStarted` などの、時刻を観測した事実が決める。
    NodeSessionProjected {
        execution_id: String,
        node_execution_id: String,
        session: WorkspaceNodeSessionProjection,
    },
    NodeCommandPrepared {
        execution_id: String,
        node_execution_id: String,
        display_command: String,
        shell: Option<String>,
        cwd: Option<String>,
        timestamp: f64,
    },
    NodeArtifactProduced {
        execution_id: String,
        node_execution_id: String,
        command_result_candidate: Option<WorkspaceCommandResult>,
        timestamp: f64,
    },
    NodeCompleted {
        execution_id: String,
        node_execution_id: String,
        timestamp: f64,
    },
    NodeApprovalRequested {
        execution_id: String,
        node_execution_id: String,
        timestamp: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceTreeError {
    IdentityMismatch,
    DuplicateNode(String),
    DuplicateNodeExecution(String),
    DuplicateSiblingOrder(String),
    /// 同じ Session をいま使っている行が 2 つある。値は Session の ID である。
    DuplicateCurrentSession(String),
    MissingParent(String),
    MissingWorkflow(String),
    MissingNodeExecution(String),
    InvalidParent(String),
    InvalidNode(String),
    ParentCycle(String),
}

impl std::fmt::Display for WorkspaceTreeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IdentityMismatch => formatter.write_str("workspace identity mismatch"),
            Self::DuplicateNode(id) => write!(formatter, "duplicate Workspace node: {id}"),
            Self::DuplicateNodeExecution(id) => {
                write!(formatter, "duplicate Workspace node execution: {id}")
            }
            Self::DuplicateSiblingOrder(id) => {
                write!(formatter, "duplicate Workspace sibling order: {id}")
            }
            Self::DuplicateCurrentSession(id) => {
                write!(formatter, "duplicate Workspace current Session: {id}")
            }
            Self::MissingParent(id) => write!(formatter, "Workspace parent is missing: {id}"),
            Self::MissingWorkflow(id) => write!(formatter, "Workspace Workflow is missing: {id}"),
            Self::MissingNodeExecution(id) => {
                write!(formatter, "Workspace node execution is missing: {id}")
            }
            Self::InvalidParent(id) => write!(formatter, "invalid Workspace parent: {id}"),
            Self::InvalidNode(id) => write!(formatter, "invalid Workspace node: {id}"),
            Self::ParentCycle(id) => write!(formatter, "Workspace parent cycle: {id}"),
        }
    }
}

impl std::error::Error for WorkspaceTreeError {}

impl WorkspaceTreeNode {
    pub(super) fn observe_background_failure(&mut self, message: &str) {
        self.error_reason = Some(message.into());
        self.background_failure = true;
        self.status_classification = self.classify_status([]);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkspaceNodeClassification {
    pub id: String,
    pub parent_id: Option<String>,
    pub execution_id: Option<String>,
    pub node_execution_id: Option<String>,
    pub kind: WorkspaceNodeKind,
    pub status: WorkspaceNodeStatus,
    pub process_presence: NodeProcessPresence,
    pub background_failure: bool,
    /// Session の活動と、会話を再開してからその活動を観測したか。Session の行だけが持つ。
    pub activity: Option<SessionActivity>,
    /// 行の NodeExecution と、その NodeExecution が接続した Session の関わり。
    pub session: NodeSessionUse,
    pub completion_signals: NodeCompletionSignalState,
    /// 新しい attempt に置き換えられた NodeExecution の行か。親の行の表示状態に数えず、Session が出す
    /// 表示状態も持たない。
    pub hidden: bool,
}

impl WorkspaceNodeClassification {
    /// 行の表示状態を決める。Node が出す表示状態、Session が出す表示状態
    /// （[`Self::session_classification`]）、子の行の表示状態 `children` のうち、最も重いものである。
    ///
    /// Node が出す表示状態は、次の順に決める。
    /// 1. バックグラウンドの失敗がある行と、承認待ちの行は `Attention`。
    /// 2. 完了した行は `Idle`。
    /// 3. プロセスが居ない（`ConfirmedAbsent`）Command の行は `Attention`。
    /// 4. Session をいま使っている（`NodeSessionUse::Current`）Session の行は、プロセスが居なければ
    ///    `Attention`。活動が `AwaitingInstruction` で、completion signal が `Pending`、`SubmitReceived`、
    ///    `StopReceived` のどれかのときも `Attention`。提出していても、応答を終えて指示を待っている
    ///    Session は、Stop が届くまで完了せず、利用者の対応が要るからである。provider によらない。
    ///    それ以外は `Active`。
    /// 5. それ以外は `Active`。Session を接続していない行と、Session を引き継がれた
    ///    （`NodeSessionUse::HandedOver`）行は、ここに当たる。
    pub(crate) fn classify(
        &self,
        children: impl IntoIterator<Item = WorkspaceNodeStatusClassification>,
    ) -> WorkspaceNodeStatusClassification {
        use WorkspaceNodeStatusClassification as C;

        let session = self.session_classification();
        let node = if self.background_failure || self.status == WorkspaceNodeStatus::Waiting {
            C::Attention
        } else if self.status == WorkspaceNodeStatus::Completed {
            C::Idle
        } else if self.kind == WorkspaceNodeKind::WorkflowCommand
            && self.process_presence == NodeProcessPresence::ConfirmedAbsent
        {
            C::Attention
        } else if self.kind == WorkspaceNodeKind::WorkflowSession
            && self.session.current().is_some()
        {
            match (
                self.process_presence,
                self.activity.map(SessionActivity::current),
                self.completion_signals,
            ) {
                (NodeProcessPresence::ConfirmedAbsent, _, _) => C::Attention,
                (
                    _,
                    Some(AgentSessionActivity::AwaitingInstruction),
                    NodeCompletionSignalState::Pending
                    | NodeCompletionSignalState::SubmitReceived
                    | NodeCompletionSignalState::StopReceived,
                ) => C::Attention,
                _ => C::Active,
            }
        } else {
            C::Active
        };
        std::iter::once(node)
            .chain(session)
            .chain(children)
            .fold(C::Idle, C::most_severe)
    }

    /// 行のうち、Session が出す表示状態を決める。Session の行でなければ None を返す。
    ///
    /// 新しい attempt に置き換えられた NodeExecution の行（`hidden`）は None を返す。Session をいま使っている
    /// 行でも、活動が何であっても同じである。置き換えられた実行は進まず、利用者の対応が要るかは、後を継いだ
    /// attempt の行が表すからである。
    /// Session を引き継がれた行（`NodeSessionUse::HandedOver`）は None を返す。その Session が出す表示状態は、
    /// Session をいま使っている NodeExecution の行にだけ出る。
    /// Session をまだ接続していない行（`NodeSessionUse::NotConnected`）は `Active` にする。
    /// Session をいま使っている行（`NodeSessionUse::Current`）は、活動から決める。`Working` は `Active`、
    /// `AwaitingAnswer` は `Attention`、`AwaitingInstruction` は `Idle` である。
    /// ただし、活動が `Working` でも、プロセスが居ない（`ConfirmedAbsent`）行と、会話を再開してから
    /// 活動をまだ観測していない（`SessionActivity::predates_resume`）行は、`Attention` にする。
    /// 応答の途中でプロセスが居なくなり、その後まだ動いていない Session だからである。
    /// この読み替えは、ここだけにある。記録した活動は、プロセスが居なくなっても、会話を
    /// 再開しても変わらない。
    fn session_classification(&self) -> Option<WorkspaceNodeStatusClassification> {
        use WorkspaceNodeStatusClassification as C;
        if self.hidden || self.kind != WorkspaceNodeKind::WorkflowSession {
            return None;
        }
        match self.session {
            NodeSessionUse::HandedOver => return None,
            NodeSessionUse::NotConnected => return Some(C::Active),
            NodeSessionUse::Current(_) => {}
        }
        let activity = self.activity.unwrap_or_default();
        Some(match activity.current() {
            AgentSessionActivity::Working
                if self.process_presence == NodeProcessPresence::ConfirmedAbsent
                    || activity.predates_resume() =>
            {
                C::Attention
            }
            AgentSessionActivity::Working => C::Active,
            AgentSessionActivity::AwaitingAnswer => C::Attention,
            AgentSessionActivity::AwaitingInstruction => C::Idle,
        })
    }

    pub(crate) fn aggregate_all(
        nodes: &[Self],
    ) -> std::collections::HashMap<String, WorkspaceNodeStatusClassification> {
        let mut by_parent = std::collections::BTreeMap::<&str, Vec<usize>>::new();
        for (index, node) in nodes.iter().enumerate().filter(|(_, node)| !node.hidden) {
            if let Some(parent) = node.parent_id.as_deref() {
                by_parent.entry(parent).or_default().push(index);
            }
        }
        fn visit(
            index: usize,
            nodes: &[WorkspaceNodeClassification],
            by_parent: &std::collections::BTreeMap<&str, Vec<usize>>,
            values: &mut [Option<WorkspaceNodeStatusClassification>],
        ) -> WorkspaceNodeStatusClassification {
            if let Some(value) = values[index] {
                return value;
            }
            let node = &nodes[index];
            values[index] = Some(node.classify([]));
            let children = by_parent
                .get(node.id.as_str())
                .into_iter()
                .flatten()
                .map(|&child| visit(child, nodes, by_parent, values))
                .collect::<Vec<_>>();
            let value = node.classify(children);
            values[index] = Some(value);
            value
        }
        let mut values = vec![None; nodes.len()];
        (0..nodes.len())
            .map(|index| {
                (
                    nodes[index].id.clone(),
                    visit(index, nodes, &by_parent, &mut values),
                )
            })
            .collect()
    }
}

pub(crate) fn session_node_title(
    manual: Option<String>,
    provider: Option<String>,
    node_name: String,
    standalone: bool,
) -> String {
    manual
        .or_else(|| standalone.then_some(provider).flatten())
        .unwrap_or(node_name)
}

/// 行に、利用者が Session に名前を付ける操作を出すかを決める。
///
/// 出すのは、Session をいま使っている（`NodeSessionUse::Current`）Session の行である。Session を
/// 接続していない行と、Session を引き継がれた行には出さない。
/// 実行を代表する行（`public_root`）には、単独の Session の行（`standalone`）のときだけ出す。
pub(crate) fn session_can_rename(
    kind: WorkspaceNodeKind,
    session: &NodeSessionUse,
    public_root: bool,
    standalone: bool,
) -> bool {
    kind == WorkspaceNodeKind::WorkflowSession
        && session.current().is_some()
        && (!public_root || standalone)
}

pub(super) fn observes_node(
    id: &str,
    execution: Option<&str>,
    node_execution: Option<&str>,
    target: &str,
) -> bool {
    id == target || execution == Some(target) || node_execution == Some(target)
}

#[derive(Clone, Copy)]
pub(crate) enum NodeTimestampObservation {
    Started(f64),
    Prepared(f64),
    Artifact(f64),
    Approval(f64),
    Completed(f64),
}

impl NodeTimestampObservation {
    pub(crate) fn snapshot(
        started: f64,
        completed: Option<f64>,
        status: NodeExecutionStatus,
        has_artifact: bool,
        execution_updated: f64,
    ) -> impl Iterator<Item = Self> {
        let settled = completed.unwrap_or(execution_updated);
        [
            Some(Self::Started(started)),
            has_artifact.then_some(Self::Artifact(settled)),
            match status {
                NodeExecutionStatus::Running => None,
                NodeExecutionStatus::WaitingApproval => Some(Self::Approval(execution_updated)),
                NodeExecutionStatus::Completed => Some(Self::Completed(settled)),
            },
        ]
        .into_iter()
        .flatten()
    }

    pub(crate) fn from_structure_fact(fact: &WorkspaceStructureFact) -> Option<(&str, &str, Self)> {
        use WorkspaceStructureFact as F;
        let (execution, node, change) = match fact {
            F::NodeStarted {
                execution_id,
                node_execution_id,
                timestamp,
                ..
            } => (execution_id, node_execution_id, Self::Started(*timestamp)),
            F::NodeCommandPrepared {
                execution_id,
                node_execution_id,
                timestamp,
                ..
            } => (execution_id, node_execution_id, Self::Prepared(*timestamp)),
            F::NodeArtifactProduced {
                execution_id,
                node_execution_id,
                timestamp,
                ..
            } => (execution_id, node_execution_id, Self::Artifact(*timestamp)),
            F::NodeApprovalRequested {
                execution_id,
                node_execution_id,
                timestamp,
                ..
            } => (execution_id, node_execution_id, Self::Approval(*timestamp)),
            F::NodeCompleted {
                execution_id,
                node_execution_id,
                timestamp,
                ..
            } => (execution_id, node_execution_id, Self::Completed(*timestamp)),
            _ => return None,
        };
        Some((execution, node, change))
    }

    pub(crate) fn timestamp(self) -> f64 {
        match self {
            Self::Started(time)
            | Self::Prepared(time)
            | Self::Artifact(time)
            | Self::Approval(time)
            | Self::Completed(time) => time,
        }
    }

    pub(crate) fn apply(self, current: u64) -> u64 {
        super::entities::max_f64_bits(current, self.timestamp().to_bits())
    }
}

#[cfg(test)]
#[path = "value_objects_test.rs"]
pub(crate) mod value_objects_tests;
