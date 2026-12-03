use super::{Artifact, NodeKindName, TokenUsage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeCompletionSignalState {
    #[default]
    Pending,
    SubmitReceived,
    StopReceived,
    Ready,
}

impl NodeCompletionSignalState {
    pub(crate) fn receive(self, signal: NodeCompletionSignal) -> Self {
        match (self, signal) {
            (Self::Pending, NodeCompletionSignal::Submit) => Self::SubmitReceived,
            (Self::Pending, NodeCompletionSignal::Stop) => Self::StopReceived,
            (Self::SubmitReceived, NodeCompletionSignal::Stop)
            | (Self::StopReceived, NodeCompletionSignal::Submit) => Self::Ready,
            _ => self,
        }
    }

    pub fn is_ready(self) -> bool {
        self == Self::Ready
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeCompletionSignal {
    Submit,
    Stop,
}

/// 実行木上の親参照。root の実行インスタンス以外のすべての NodeExecution が持つ。
///
/// 親は sequence / fanout / delegate を宣言した Session の実行インスタンスを node_execution_id で
/// 直接指す。ループで同名 node のインスタンスが複数並ぶ実行木でも一意に決まる。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExecutionParentRef {
    pub parent_id: String,
    relation: ExecutionParentRelation,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ExecutionParentRelation {
    Sequence,
    Fanout(FanoutSlot),
    Delegate,
}

impl ExecutionParentRef {
    pub fn sequence_child(parent_id: impl Into<String>) -> Self {
        Self {
            parent_id: parent_id.into(),
            relation: ExecutionParentRelation::Sequence,
        }
    }

    pub fn fanout_child(
        parent_id: impl Into<String>,
        item_index: Option<usize>,
        child_index: usize,
    ) -> Self {
        Self {
            parent_id: parent_id.into(),
            relation: ExecutionParentRelation::Fanout(FanoutSlot {
                item_index,
                child_index,
            }),
        }
    }

    pub fn delegate_child(parent_id: impl Into<String>) -> Self {
        Self {
            parent_id: parent_id.into(),
            relation: ExecutionParentRelation::Delegate,
        }
    }

    pub fn fanout_slot(&self) -> Option<FanoutSlot> {
        match self.relation {
            ExecutionParentRelation::Fanout(slot) => Some(slot),
            _ => None,
        }
    }

    pub fn is_delegate_child(&self) -> bool {
        matches!(self.relation, ExecutionParentRelation::Delegate)
    }

    pub fn is_fanout_child(&self) -> bool {
        self.fanout_slot().is_some()
    }
}

/// fanout 展開の座標（宣言順上の位置）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FanoutSlot {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub item_index: Option<usize>,
    pub child_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeExecutionStatus {
    Running,
    WaitingApproval,
    Completed,
}

impl NodeExecutionStatus {
    pub(crate) fn can_complete_standalone(
        self,
        launch: super::ExecutionTreeLaunch,
        kind: NodeKindName,
        root: bool,
    ) -> bool {
        launch == super::ExecutionTreeLaunch::Session
            && kind == NodeKindName::Session
            && root
            && self.is_active()
    }

    pub(crate) fn accepts_approval(self, workflow: bool) -> bool {
        !workflow || self == Self::WaitingApproval
    }

    pub(crate) fn apply_approval(
        &mut self,
        completed_at: &mut Option<f64>,
        workflow: bool,
        timestamp: f64,
    ) -> bool {
        if !self.accepts_approval(workflow) {
            return false;
        }
        *self = Self::Completed;
        *completed_at = Some(timestamp);
        true
    }

    pub(crate) fn can_restart(self, kind: NodeKindName) -> bool {
        !kind.is_composite_kind()
            && (self == Self::Running
                || (kind == NodeKindName::Session && self == Self::WaitingApproval))
    }

    pub fn can_retry(self, kind: NodeKindName, presence: NodeProcessPresence) -> bool {
        self == Self::Running
            && kind == NodeKindName::Command
            && presence == NodeProcessPresence::ConfirmedAbsent
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::WaitingApproval => "waiting_approval",
            Self::Completed => "completed",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::WaitingApproval)
    }

    /// 成果を出して完了した実行の状態か。`superseded_by` は、その実行を置き換えた実行の ID である。
    /// 新しい attempt に置き換えられた実行は、状態が `Completed` でも含まない。
    pub fn completed_with_result(self, superseded_by: Option<&str>) -> bool {
        self == Self::Completed && superseded_by.is_none()
    }
}

/// event replay から構築する node 実行 1 回分の read model。
#[derive(Debug, Clone, PartialEq)]
pub struct NodeExecution {
    pub worktree: Option<crate::domain::workflow::IsolatedWorktree>,
    pub id: String,
    pub execution_id: String,
    pub node_name: String,
    pub kind: NodeKindName,
    pub attempt: u32,
    pub status: NodeExecutionStatus,
    /// この実行を置き換えた、新しい attempt の NodeExecution の ID。
    /// 置き換えられていなければ None。
    ///
    /// 置き換えられた実行の `status` は `Completed` である。
    /// 成果を出して完了した実行と区別するときは、この値を見る。
    pub superseded_by: Option<String>,
    pub process_presence: NodeProcessPresence,
    pub session_id: Option<String>,
    pub display_command: Option<String>,
    pub shell: Option<String>,
    pub cwd: Option<String>,
    pub result_summary: Option<String>,
    pub artifact: Option<Artifact>,
    pub token_usage: Option<TokenUsage>,
    pub parent: Option<ExecutionParentRef>,
    pub completion_signals: NodeCompletionSignalState,
    pub started_at: f64,
    pub completed_at: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeProcessPresence {
    Live,
    ConfirmedAbsent,
    #[default]
    Unknown,
}

impl NodeProcessPresence {
    pub fn can_resume_session(self, kind: NodeKindName) -> bool {
        kind == NodeKindName::Session && self == Self::ConfirmedAbsent
    }

    /// 実行木のアーカイブが、この Node のプロセスを止めることになるか。
    ///
    /// Session と Command の Node で、プロセスが居ないと確かめられていないときに true。
    /// 在否が不明の Node は、プロセスが居るものとして扱う。
    /// Sequence と Fanout の Node はプロセスを持たないので false。
    pub fn archive_stops_process(self, kind: NodeKindName) -> bool {
        !kind.is_composite_kind() && self != Self::ConfirmedAbsent
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::ConfirmedAbsent => "confirmed_absent",
            Self::Unknown => "unknown",
        }
    }
}

impl NodeExecution {
    /// 今も進む実行か。
    ///
    /// 完了した実行は進まない。新しい attempt に置き換えられた実行も、完了した実行である。
    pub fn is_active(&self) -> bool {
        self.status.is_active()
    }

    /// 成果を出して完了した実行か。新しい attempt に置き換えられた実行は含まない。
    pub fn completed_with_result(&self) -> bool {
        self.status
            .completed_with_result(self.superseded_by.as_deref())
    }

    /// Retry できるか。置き換えられた実行は Retry できない。
    pub fn can_retry(&self) -> bool {
        self.is_active() && self.status.can_retry(self.kind, self.process_presence)
    }

    pub fn can_resume_session(&self) -> bool {
        self.process_presence.can_resume_session(self.kind)
    }

    pub fn is_fanout_child(&self) -> bool {
        self.parent
            .as_ref()
            .is_some_and(ExecutionParentRef::is_fanout_child)
    }
}

#[cfg(test)]
#[path = "node_execution_test.rs"]
mod node_execution_tests;
