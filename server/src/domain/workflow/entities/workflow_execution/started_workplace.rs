use crate::domain::workflow::value_objects::{ConversationInheritance, IsolatedWorktree};

/// 開始の事実から決めた、NodeExecution の作業場所。
///
/// 接続の事実とは照らさない。AgentSession の作業場所を決めるとき（`session_fields_from_facts`）に、
/// Session をいま使っている NodeExecution について 1 度だけ決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartedWorkplace<'a> {
    /// 実行木の worktree。
    Root,
    /// 専用の worktree。NodeExecution が作ったものか、祖先のものである。
    Isolated(&'a IsolatedWorktree),
    /// 祖先の開始の事実が再生の範囲に無くて、決められない。
    Unknown,
}

impl<'a> StartedWorkplace<'a> {
    /// NodeExecution 自身から root へ向かう順の、会話と worktree の始まり方 `chain` から、作業場所を決める。
    ///
    /// どこで止めてどの worktree を採るかは `ConversationInheritance::try_effective_worktree` が決める。
    /// 作業場所が決まる前に、祖先の値を引けなかったら（`Err`）、`Unknown` を返す。
    pub fn of_chain<E>(
        chain: impl IntoIterator<Item = Result<&'a ConversationInheritance, E>>,
    ) -> Self {
        match ConversationInheritance::try_effective_worktree(chain) {
            Ok(Some(worktree)) => Self::Isolated(worktree),
            Ok(None) => Self::Root,
            Err(_) => Self::Unknown,
        }
    }
}

#[cfg(test)]
#[path = "started_workplace_test.rs"]
mod started_workplace_tests;
