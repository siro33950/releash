use crate::domain::workflow::NodeFact;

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
