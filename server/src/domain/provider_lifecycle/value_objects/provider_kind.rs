#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    Claude,
    Codex,
}

/// 親（Session の会話そのもの）の応答の様子と、サブエージェントが利用者の許可を待っているかを、
/// provider の何から決めるか。
///
/// 決めるのは [`ProviderKind::activity_source`] だけである。1 つの provider では、どちらも、同じ 1 つの
/// ものから決める。Session の活動（`AgentSessionActivity`）は、親の応答の様子と、サブエージェントの
/// 様子と、provider が Terminal に知らせた `Blocked` の記録から決まる（`ConversationProgress::activity`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivitySource {
    /// provider の hook の通知（利用者の入力、tool の実行の前後、承認の要求、応答の失敗）。
    HookNotification,
    /// provider が Terminal に知らせる状態（`TerminalProgramStatuses`）。
    ProgramStatus,
}

/// 親が応答を正常に終えた後に、背景の作業（サブエージェントと、Claude の workflow）が動作中かを、
/// provider の何から決めるか。
///
/// 決めるのは [`ProviderKind::background_work_source`] だけである。1 つの provider の背景の作業が
/// 動作中かは、1 つのものから決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundWorkSource {
    /// Stop の通知が持つ、動作中の背景の作業の一覧。
    StopNotification,
    /// サブエージェントの会話の記録。
    SubagentTranscript,
}

impl ProviderKind {
    pub(crate) fn supported() -> &'static [Self] {
        &[Self::Claude, Self::Codex]
    }

    /// この provider の、親の応答の様子と、サブエージェントが利用者の許可を待っているかを、何から
    /// 決めるかを返す。
    ///
    /// Claude は `HookNotification`、Codex は `ProgramStatus` である。
    /// Codex は、承認の要求の通知を、自動の審査や利用者への確認より前に出し、エラーや中断で応答を
    /// 終えたことを通知しない。利用者の操作を待っているかと、応答を終えたかは、Codex が Terminal に
    /// 知らせる状態にだけ現れる。サブエージェントの承認の要求も同じである。Codex は、表示していない
    /// サブエージェントの承認の要求を、表示中の画面に出して、Terminal に `Blocked` を知らせる。
    /// Stop の受領と、Terminal の `Blocked` の記録は、この決め方によらない。Stop は workflow が所有する
    /// 事実で、どの provider でも、親が応答を正常に終えたことを表す（`ConversationProgresses::stopped`）。
    /// `Blocked` の記録は、どの provider でも、活動を `AwaitingAnswer` にする
    /// （`ConversationProgress::reflect`）。
    pub fn activity_source(self) -> ActivitySource {
        match self {
            Self::Claude => ActivitySource::HookNotification,
            Self::Codex => ActivitySource::ProgramStatus,
        }
    }

    /// この provider の背景の作業が動作中かを、何から決めるかを返す。
    ///
    /// Claude は `StopNotification`、Codex は `SubagentTranscript` である。
    /// Claude の Stop の通知は、動作中の背景の作業の一覧を持つ。Codex の Stop の通知は、持たない。
    /// Codex のサブエージェントは、エラーで終えたときと、中断されたときに、hook の通知を出さない。
    /// 親が続きの入力を渡して始めた 2 回目以降の応答も、開始の通知を出さない。応答の開始と終わりが
    /// どちらも残るのは、サブエージェントの会話の記録だけである。
    /// この決め方は、Stop の通知から背景の作業を決める規則（`BackgroundWorkAtStop::at_stop`）、
    /// サブエージェントが起こされた通知を反映するかを決める規則
    /// （`ProviderPayloadInterpretation::subagent`）、会話の記録を読む側
    /// （`ProviderSubagentTranscriptReader`）が使う。
    pub fn background_work_source(self) -> BackgroundWorkSource {
        match self {
            Self::Claude => BackgroundWorkSource::StopNotification,
            Self::Codex => BackgroundWorkSource::SubagentTranscript,
        }
    }

    /// 利用者に見せる provider の名前。
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
        }
    }
}

#[cfg(test)]
#[path = "provider_kind_test.rs"]
mod provider_kind_tests;
