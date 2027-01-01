use crate::domain::workflow::NodeFact;
use crate::domain::workspace_tree::WorkspaceIdentity;

use super::aggregates::{
    AgentSessionMutationOutcome, AgentSessionTreeLocation, ConversationAdvance,
};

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

/// Session の活動と、会話を再開してからその活動を観測したか、最初の指示の受け付けを反映したか。
///
/// 記録した事実から、いまの活動を導く。どの事実で活動が替わるかは、この型だけが決める。AgentSession の
/// 操作と、事実の再生は、どちらもこの型の遷移を使う。
/// 替わった後の活動が何かは、この型では決めない。provider の知らせから活動を決めるのは
/// `ConversationProgress` で、決めた活動は、事実が持っている。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SessionActivity {
    current: AgentSessionActivity,
    predates_resume: bool,
    /// 最初の指示の受け付けを、活動に反映し終えたか。
    instructed: bool,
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
            ..self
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
    /// - 活動の観測（`AgentActivityObserved`）は、[`Self::observed`] で進める。
    /// - 会話の再開（`ResumeRequested`）は、[`Self::resumed`] で進める。
    /// - Stop の受領（`StopReceived`）は、活動だけを、事実が持つ Stop の後の活動
    ///   （`StopReceivedFact::activity_after_stop`）にする。Stop は workflow が所有する事実で、実行木が
    ///   受け付けたものだけが記録される。読み込めない実行木の Session では、Stop は記録されず、活動は
    ///   変わらない。
    /// - Session の接続（`SessionAttached`）は、最初の指示を受け付けた接続
    ///   （`initial_instruction_admitted` が true）で、最初の指示の受け付けをまだ反映していなければ、
    ///   活動を、最初の指示を受け付けて起こしたばかりの会話の活動
    ///   （`ConversationProgress::activity_at_launch`）にして、反映し終えたことにする。最初の指示を
    ///   渡して起動した Session は、provider の通知が 1 件も届く前から、その活動である。反映し終えた
    ///   後の接続では、変わらない。provider の会話の関連付けも、最初の指示を受け付けた接続として
    ///   記録されるからである。最初の指示を受け付けていない接続でも、変わらない。
    ///
    /// ほかの事実では変わらない。プロセスの終了（`ProcessExited`）でも、アーカイブ（`ArchiveRequested`）でも、
    /// 復元（`RestoreRequested`）でも変わらない。どれも活動の観測ではない。プロセスが居なくなる前の
    /// 活動を残すのは、行の分類が、居なくなる前の活動から色を決めるからである。
    pub fn after_fact(self, fact: &NodeFact) -> Self {
        match fact {
            NodeFact::AgentActivityObserved(event) => self.observed(event.activity),
            NodeFact::ResumeRequested => self.resumed(),
            NodeFact::StopReceived(stop) => Self {
                current: stop.activity_after_stop,
                ..self
            },
            NodeFact::SessionAttached(attachment)
                if attachment.initial_instruction_admitted && !self.instructed =>
            {
                Self {
                    current: super::aggregates::ConversationProgress::activity_at_launch(true),
                    instructed: true,
                    ..self
                }
            }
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

    pub(crate) fn location(&self) -> &AgentSessionTreeLocation {
        &self.location
    }

    pub fn workspace(&self) -> &WorkspaceIdentity {
        &self.workspace
    }

    /// 会話の進み具合の候補 `advance` の活動（`ConversationAdvance::activity`）の観測を受け付ける
    /// （[`Self::observe`]）。
    ///
    /// - 記録するものが無ければ、記録し終えた候補を返す（`AlreadyRecorded`）。候補の活動は、この
    ///   AgentSession に、すでに記録されている。記録の結果は `AlreadyApplied` である。
    /// - 記録する観測が在れば、その観測と候補を、1 つの値で返す（`Unrecorded`）。
    ///
    /// `advance` が、この AgentSession の候補（`ConversationAdvance::agent_session_id`）でなければ、
    /// 受け付けずに None を返す。
    pub fn observe_advance(
        self,
        advance: ConversationAdvance,
    ) -> Option<ObservedConversationAdvance> {
        if advance.agent_session_id() != self.agent_session_id {
            return None;
        }
        Some(match self.observe(advance.activity()) {
            Some(observation) => {
                ObservedConversationAdvance::Unrecorded(UnrecordedConversationAdvance {
                    advance,
                    observation,
                })
            }
            None => ObservedConversationAdvance::AlreadyRecorded(RecordedConversationAdvance {
                advance,
                outcome: AgentSessionMutationOutcome::AlreadyApplied,
            }),
        })
    }

    /// まだ記録していない候補 `unrecorded` の活動が、この AgentSession に記録されていれば
    /// （[`Self::has_recorded`]）、記録し終えた候補を返す。記録の結果は `Applied` である。
    ///
    /// 判定に使うのは、この値が、記録された事実から復元して持っている活動だけである。
    /// 候補の活動が記録されていなければ、None を返す。`unrecorded` が、この AgentSession の
    /// 候補でないときも、None を返す。
    /// `unrecorded` の観測を記録した repository が返す値（`AgentSessionRepository::save_activity`）には、
    /// 候補の活動が記録されている。
    pub fn confirm_recorded(
        &self,
        unrecorded: UnrecordedConversationAdvance,
    ) -> Option<RecordedConversationAdvance> {
        let advance = unrecorded.advance;
        if advance.agent_session_id() != self.agent_session_id
            || !self.has_recorded(advance.activity())
        {
            return None;
        }
        Some(RecordedConversationAdvance {
            advance,
            outcome: AgentSessionMutationOutcome::Applied,
        })
    }

    /// 活動 `activity` の観測を受け付ける。
    ///
    /// 活動 `activity` が記録されていれば（[`Self::has_recorded`]）、None を返す。記録するものは無い。
    /// それ以外は、記録する観測を返す。
    /// 会話を再開してから最初の観測は、活動が同じでも記録する。行の色が、その記録で、
    /// プロセスが居なくなる前の活動から決めた色から、今の活動の色に変わるからである。
    /// 活動が分からないときも、記録する。
    fn observe(self, activity: AgentSessionActivity) -> Option<AcceptedActivityObservation> {
        if self.has_recorded(activity) {
            return None;
        }
        Some(AcceptedActivityObservation {
            agent_session_id: self.agent_session_id,
            location: self.location,
            workspace: self.workspace,
            activity,
        })
    }

    /// 活動 `activity` が、この AgentSession に記録されているか。
    ///
    /// 活動が分かっていて、`activity` と同じで、会話を再開してからの観測が済んでいれば、true を返す。
    fn has_recorded(&self, activity: AgentSessionActivity) -> bool {
        self.activity
            .is_some_and(|current| current == current.observed(activity))
    }
}

/// 受け付けた活動の観測。`SessionActivityRecording` だけが作る。
///
/// 記録する先は、`location` の実行木と NodeExecution である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedActivityObservation {
    agent_session_id: String,
    location: AgentSessionTreeLocation,
    workspace: WorkspaceIdentity,
    activity: AgentSessionActivity,
}

impl AcceptedActivityObservation {
    pub fn agent_session_id(&self) -> &str {
        &self.agent_session_id
    }

    pub fn location(&self) -> &AgentSessionTreeLocation {
        &self.location
    }

    /// 観測を受け付けた AgentSession の workspace。
    pub fn workspace(&self) -> &WorkspaceIdentity {
        &self.workspace
    }

    pub fn activity(&self) -> AgentSessionActivity {
        self.activity
    }
}

/// AgentSession が活動の観測を受け付けた、会話の進み具合の候補。
///
/// 作るのは `SessionActivityRecording::observe_advance` だけである。
#[derive(Debug)]
pub enum ObservedConversationAdvance {
    /// 候補の活動は、AgentSession に、すでに記録されている。記録するものは無い。
    AlreadyRecorded(RecordedConversationAdvance),
    /// 候補の活動は、AgentSession に、まだ記録されていない。
    Unrecorded(UnrecordedConversationAdvance),
}

/// 活動の観測を、まだ記録していない、会話の進み具合の候補。
///
/// 作るのは `SessionActivityRecording::observe_advance` だけである。
/// この値では、持っている会話の進み具合を替えられない。記録する観測（[`Self::observation`]）を
/// 記録した後の AgentSession が、候補の活動が記録されていることを確かめて、記録し終えた候補にする
/// （`SessionActivityRecording::confirm_recorded`）。
#[derive(Debug)]
pub struct UnrecordedConversationAdvance {
    advance: ConversationAdvance,
    observation: AcceptedActivityObservation,
}

impl UnrecordedConversationAdvance {
    /// 記録する観測。
    pub fn observation(&self) -> &AcceptedActivityObservation {
        &self.observation
    }
}

/// 活動の観測を記録し終えた、会話の進み具合の候補。
///
/// 作るのは `SessionActivityRecording` だけである（`observe_advance`、`confirm_recorded`）。どちらも、
/// 候補の活動が AgentSession に記録されていることを、記録された事実から復元した値で確かめて作る。
/// ほかに、この値を作る手段は無い。
/// 持っている会話の進み具合を候補に替える操作（`ConversationProgresses::settle`）は、この値を引数に
/// 取る。活動が AgentSession に記録されていない候補では、進み具合を替えられない。
#[derive(Debug)]
pub struct RecordedConversationAdvance {
    advance: ConversationAdvance,
    outcome: AgentSessionMutationOutcome,
}

impl RecordedConversationAdvance {
    /// 記録の結果。候補の活動の観測を記録したなら `Applied`、すでに記録されていて、記録するものが
    /// 無かったなら `AlreadyApplied` である。
    pub fn outcome(&self) -> AgentSessionMutationOutcome {
        self.outcome
    }

    /// 記録し終えた候補を取り出す。`ConversationProgresses::settle` だけが使う。
    pub(in crate::domain::agent_session) fn into_advance(self) -> ConversationAdvance {
        self.advance
    }
}

#[cfg(test)]
#[path = "activity_test.rs"]
mod activity_tests;
