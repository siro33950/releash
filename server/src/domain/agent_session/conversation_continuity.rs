//! AgentSession の会話を、AgentSession の作業場所で使い続けられるか。

/// AgentSession の会話を、AgentSession の作業場所で使い続けられるか。
///
/// 再開できる会話が残っているか（`AgentSession::has_recoverable_conversation`）と、AgentSession の
/// 作業場所が在るかを観測した値から決める（[`Self::observed`]）。
/// 作業場所は、AgentSession をいま使っている NodeExecution の作業場所である。会話を引き継いだ呼び出しでは、
/// 会話を始めた作業場所とは限らない。会話を始めた作業場所が在るかは、使い続けられるかに関わらない。
/// 使い続けられるかと、使い続けられない理由の優先順を決める規則は、ここだけが持つ。
/// 使い続けられないときに何をするかは、結果を受け取る側が決める。AgentSession は、起動を受け付けるか
/// （`AgentSession::authorize_resume`）を決める。実行木は、呼び出しの契機ごとの操作
/// （`ExecutionTree::absent_inherited_session_launch`、`ExecutionTree::session_resume_action`）で、
/// 新しい Session を起動するか、attempt を作り直すかを決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationContinuity {
    /// 再開できる会話が残っていて、作業場所も在る。同じ会話を使い続けられる。
    Resumable,
    /// 作業場所は在るが、再開できる会話が残っていない。
    ConversationLost,
    /// 作業場所が無い。再開できる会話が残っているかに関わらず、プロセスを起こせない。
    WorktreeMissing,
}

impl ConversationContinuity {
    /// `conversation_recoverable` は、AgentSession に再開できる会話が残っているか、`worktree_exists` は、
    /// その AgentSession の作業場所が在るかである。
    pub fn observed(conversation_recoverable: bool, worktree_exists: bool) -> Self {
        match (worktree_exists, conversation_recoverable) {
            (false, _) => Self::WorktreeMissing,
            (true, false) => Self::ConversationLost,
            (true, true) => Self::Resumable,
        }
    }
}
