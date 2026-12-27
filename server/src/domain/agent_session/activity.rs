use crate::domain::terminal_surface::entities::TerminalProgramStatuses;
use crate::domain::workflow::NodeFact;
use crate::domain::workspace_tree::WorkspaceIdentity;

use super::aggregates::AgentSessionTreeLocation;

/// AgentSession が今していること。行の表示状態のうち、Session が出す色のもとになる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AgentSessionActivity {
    /// 応答の途中である。
    Working,
    /// provider が利用者に回答を求めて、待っている。
    AwaitingAnswer,
    /// 応答を終えて、次の指示を待っている。
    #[default]
    AwaitingInstruction,
}

impl AgentSessionActivity {
    /// provider が Terminal に知らせている状態の記録 `statuses` から、活動を決める。
    ///
    /// 次の順に決める。
    /// 1. 状態が `Blocked` の記録が 1 つでも在れば（`TerminalProgramStatuses::has_blocked`）、
    ///    `AwaitingAnswer`。根の記録の状態によらない。
    /// 2. 根の記録（`TerminalProgramStatuses::root`）の状態が `Working` なら、`Working`。
    /// 3. それ以外は、`AwaitingInstruction`。根の記録の状態が `Idle`、`Done`、`Error` のどれかのときと、
    ///    根の記録が無いときである。
    ///
    /// 根の記録は、provider が会話について知らせる状態である。根の下の記録は、起動時の確認画面の
    /// ように、会話とは別に知らせる状態である。
    /// 活動は、いまの記録だけで決まる。記録がそこに至るまでの知らせの順序と、前の活動は使わない。
    /// 記録が変わるたびに読まなくても、最後に読んだ記録から決めた活動は、知らせを 1 件ずつ順に
    /// 反映したときの活動と同じである。
    pub fn reported_by(statuses: &TerminalProgramStatuses) -> Self {
        if statuses.has_blocked() {
            Self::AwaitingAnswer
        } else if statuses.root() == Some(crate::domain::terminal_surface::ProgramStatus::Working) {
            Self::Working
        } else {
            Self::AwaitingInstruction
        }
    }
}

/// Session の活動と、会話を再開してからその活動を観測したか。
///
/// 遷移は、この型だけが決める。AgentSession の操作と、事実の再生は、どちらもこの型の遷移を使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SessionActivity {
    current: AgentSessionActivity,
    predates_resume: bool,
}

impl SessionActivity {
    /// 最後に観測した活動。
    pub fn current(self) -> AgentSessionActivity {
        self.current
    }

    /// 会話を再開してから、活動をまだ観測していないか。true の間、`current` は、
    /// プロセスが居なくなる前の活動である。
    pub fn predates_resume(self) -> bool {
        self.predates_resume
    }

    /// 活動 `activity` を観測した後の値。活動を `activity` にし、再開してからの観測が済んだことにする。
    pub fn observed(self, activity: AgentSessionActivity) -> Self {
        Self {
            current: activity,
            predates_resume: false,
        }
    }

    /// 同じ会話でプロセスを起こした後の値。活動は変えず、再開してから活動をまだ観測していないことにする。
    pub fn resumed(self) -> Self {
        Self {
            predates_resume: true,
            ..self
        }
    }

    /// 事実 `fact` を受けた後の値を決める。
    ///
    /// 活動の観測（`AgentActivityObserved`）は [`Self::observed`]、会話の再開（`ResumeRequested`）は
    /// [`Self::resumed`] で進める。Stop の受領（`StopReceived`）は、活動だけを `AwaitingInstruction` にする。
    /// Stop は workflow が所有する事実で、実行木が受け付けたものだけが記録される。読み込めない実行木の
    /// Session では、Stop は記録されず、活動は変わらない。
    /// ほかの事実では変わらない。プロセスの終了（`ProcessExited`）でも、アーカイブ（`ArchiveRequested`）でも、
    /// 復元（`RestoreRequested`）でも変わらない。どれも活動の観測ではない。プロセスが居なくなる前の
    /// 活動を残すのは、行の分類が、居なくなる前の活動から色を決めるからである。
    pub fn after_fact(self, fact: &NodeFact) -> Self {
        match fact {
            NodeFact::AgentActivityObserved(event) => self.observed(event.activity),
            NodeFact::ResumeRequested => self.resumed(),
            NodeFact::StopReceived(_) => Self {
                current: AgentSessionActivity::AwaitingInstruction,
                ..self
            },
            _ => self,
        }
    }
}

/// 活動の観測を受け付けるために読む、AgentSession の一部。
///
/// 持つのは、活動を記録する先（AgentSession をいま使っている NodeExecution）、workspace、
/// その NodeExecution に記録された事実から分かる活動だけである。lifecycle も、会話の関連付けも持たない。
/// 活動の観測は、provider の通知のたびに届く。AgentSession の全体を読み込まずに受け付けるために、
/// この型を使う。活動の観測を受け付ける規則は、この型だけが持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionActivityRecording {
    agent_session_id: String,
    location: AgentSessionTreeLocation,
    workspace: WorkspaceIdentity,
    activity: Option<SessionActivity>,
}

impl SessionActivityRecording {
    /// AgentSession `agent_session_id` をいま使っている NodeExecution `location` に記録された事実
    /// `facts` から復元する。
    ///
    /// `facts` には、その NodeExecution の、活動の観測（`AgentActivityObserved`）、Stop の受領
    /// （`StopReceived`）、会話の再開（`ResumeRequested`）を、記録された順に渡す。それぞれ最後の 1 件で
    /// 足りる。活動の観測は、それより前の事実の結果を上書きするからである。ほかの事実は、渡しても
    /// 結果を変えない。
    /// 活動の観測が 1 件も無いとき、活動は分からない。その AgentSession は、前の NodeExecution の間に
    /// 観測した活動を引き継いでいるが、ここでは前の NodeExecution の事実を読まないからである。
    pub fn restore<'a>(
        agent_session_id: String,
        location: AgentSessionTreeLocation,
        workspace: WorkspaceIdentity,
        facts: impl IntoIterator<Item = &'a NodeFact>,
    ) -> Self {
        let activity = facts.into_iter().fold(None, |activity, fact| match fact {
            NodeFact::AgentActivityObserved(_) => Some(SessionActivity::after_fact(
                activity.unwrap_or_default(),
                fact,
            )),
            _ => activity.map(|activity: SessionActivity| activity.after_fact(fact)),
        });
        Self {
            agent_session_id,
            location,
            workspace,
            activity,
        }
    }

    pub fn workspace(&self) -> &WorkspaceIdentity {
        &self.workspace
    }

    /// 活動 `activity` の観測を受け付ける。
    ///
    /// 活動が分かっていて、`activity` と同じで、会話を再開してからの観測が済んでいれば、None を返す。
    /// 記録するものは無い。それ以外は、記録する観測を返す。
    /// 会話を再開してから最初の観測は、活動が同じでも記録する。行の色が、その記録で、
    /// プロセスが居なくなる前の活動から決めた色から、今の活動の色に変わるからである。
    /// 活動が分からないときも、記録する。
    pub fn observe(self, activity: AgentSessionActivity) -> Option<AcceptedActivityObservation> {
        if self
            .activity
            .is_some_and(|current| current == current.observed(activity))
        {
            return None;
        }
        Some(AcceptedActivityObservation {
            agent_session_id: self.agent_session_id,
            location: self.location,
            activity,
        })
    }
}

/// 受け付けた活動の観測。`SessionActivityRecording::observe` だけが作る。
///
/// 記録する先は、`location` の実行木と NodeExecution である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedActivityObservation {
    agent_session_id: String,
    location: AgentSessionTreeLocation,
    activity: AgentSessionActivity,
}

impl AcceptedActivityObservation {
    pub fn agent_session_id(&self) -> &str {
        &self.agent_session_id
    }

    pub fn location(&self) -> &AgentSessionTreeLocation {
        &self.location
    }

    pub fn activity(&self) -> AgentSessionActivity {
        self.activity
    }
}

#[cfg(test)]
#[path = "activity_test.rs"]
mod activity_tests;
