#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    Claude,
    Codex,
}

/// Session の活動（`AgentSessionActivity`）を、provider の何から決めるか。
///
/// 決めるのは [`ProviderKind::activity_source`] だけである。1 つの provider の活動は、1 つのものから決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivitySource {
    /// provider の hook の通知（利用者の入力、tool の実行の前後、承認の要求、応答の失敗）。
    HookNotification,
    /// provider が Terminal に知らせる状態（`TerminalProgramStatuses`）。
    ProgramStatus,
}

impl ProviderKind {
    pub(crate) fn supported() -> &'static [Self] {
        &[Self::Claude, Self::Codex]
    }

    /// この provider の Session の活動を、何から決めるかを返す。
    ///
    /// Claude は `HookNotification`、Codex は `ProgramStatus` である。
    /// Codex は、承認の要求の通知を、自動の審査や利用者への確認より前に出し、エラーや中断で応答を
    /// 終えたことを通知しない。利用者の操作を待っているかと、応答を終えたかは、Codex が Terminal に
    /// 知らせる状態にだけ現れる。
    /// Stop の受領は、活動の決め方によらない。Stop は workflow が所有する事実で、どの provider でも
    /// 活動を `AwaitingInstruction` にする（`SessionActivity::after_fact`）。
    pub fn activity_source(self) -> ActivitySource {
        match self {
            Self::Claude => ActivitySource::HookNotification,
            Self::Codex => ActivitySource::ProgramStatus,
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
