use std::collections::HashMap;

use crate::domain::agent_session::{
    AgentSessionActivity, BackgroundWorkAtStop, RecordedConversationAdvance,
};
use crate::domain::terminal_surface::entities::TerminalProgramStatuses;
use crate::domain::terminal_surface::{TerminalProgramStatusesVersion, TerminalRuntimeGeneration};
use crate::domain::workflow::ReceivedProviderStop;

use super::{ConversationNotice, ConversationProgress, ConversationReading, TranscribedSubagent};

/// サーバが覚えている、AgentSession ごとの会話の進み具合。
///
/// AgentSession の ID ごとに、進み具合（[`ConversationProgress`]）を 1 つ持つ。覚え始めるのは
/// AgentSession を起こしたとき（[`Self::launched`]）である。サーバが再起動する前に起こした AgentSession
/// は、覚えていない。親が指示を待っている進み具合（`ConversationProgress::unremembered`）として扱う。
/// 覚えていない AgentSession は、その進み具合を進めたとき（[`Self::settle`]、[`Self::stop_received`]）
/// か、プロセスが居なくなったとき（[`Self::process_exited`]）に、覚える。忘れるのは、AgentSession が
/// 無くなったとき（[`Self::forget`]）である。
///
/// provider の hook の通知（`ConversationNotice`）は [`Self::notified`] で、provider が書いた記録から
/// 読んだ様子（`ConversationReading`）は [`Self::read`] で受ける。どちらも、持っている進み具合を
/// 変えずに、受けた後の進み具合と、記録する活動を、1 つの候補（[`ConversationAdvance`]）にして返す。
/// hook の通知は、進み具合を変えなくても、必ず候補になる。読んだ様子は、新しくなければ候補に
/// ならない。候補の活動の観測を受け付けるのは、AgentSession
/// である（`SessionActivityRecording::observe_advance`）。AgentSession は、候補の活動が記録されて
/// いることを、記録された事実から復元した値で確かめて、記録し終えた候補
/// （`RecordedConversationAdvance`）にする（`SessionActivityRecording::observe_advance`、
/// `SessionActivityRecording::confirm_recorded`）。
/// 持っている進み具合を候補に替えるのは [`Self::settle`] だけで、記録し終えた候補を引数に取る。
/// AgentSession が観測を受け付けていない候補でも、活動が AgentSession に記録されていない候補でも、
/// 進み具合を替えられない。[`Self::settle`] に渡されなかった候補は、何も残さない。持っている進み具合は
/// 変わらないので、同じ知らせをもう一度受けられる。
/// 親が応答を正常に終えた通知（Stop）は、[`Self::stopped`] で受ける。Stop を受けた後の進み具合の候補
/// （[`ConversationAfterStop`]）を返す。Stop を受け付けるのは、実行木である
/// （`WorkflowExecution::record_provider_stop`）。実行木は、受け付けた Stop（`ReceivedProviderStop`）に、
/// 渡された候補を持たせて返す。持っている進み具合を Stop の候補に替えるのは [`Self::stop_received`]
/// だけで、受け付けた Stop を引数に取り、その Stop が持つ候補に替える。実行木が受け付けていない Stop の
/// 候補にも、別の Stop の候補にも、進み具合を替えられない。
/// 持っている進み具合が変わるのは、[`Self::launched`]、[`Self::process_exited`]、[`Self::forget`]、
/// [`Self::settle`]、[`Self::stop_received`] だけである。
/// 記録は保存しない。サーバが再起動すると無くなる。
#[derive(Debug, Default)]
pub struct ConversationProgresses {
    sessions: HashMap<String, RememberedConversation>,
    /// 次に進み具合を替えるときに付ける番号。
    next_revision: u64,
}

#[derive(Debug)]
struct RememberedConversation {
    progress: ConversationProgress,
    /// この進み具合に替えたときに付けた番号。同じ番号は、ほかの AgentSession にも、同じ AgentSession の
    /// 前の進み具合にも付かない。
    revision: u64,
}

/// provider の知らせを受けた後の、1 つの AgentSession の進み具合の候補。
///
/// 作るのは [`ConversationProgresses::notified`] と [`ConversationProgresses::read`] だけである。
/// Stop を受けた後の候補は、別の型
/// （[`ConversationAfterStop`]）である。
/// どの AgentSession の、どの進み具合から作ったかを持つ。
/// この値のままでは、持っている進み具合を替えられない。AgentSession が、候補の活動の観測を受け付けて
/// （`SessionActivityRecording::observe_advance`）、候補の活動が記録されていることを確かめて、
/// 記録し終えた候補（`RecordedConversationAdvance`）にする。
#[derive(Debug)]
pub struct ConversationAdvance {
    agent_session_id: String,
    /// 候補のもとにした進み具合の番号。覚えていない AgentSession から作ったときは None である。
    base: Option<u64>,
    next: ConversationProgress,
    activity: AgentSessionActivity,
}

impl ConversationAdvance {
    /// 候補の AgentSession の ID。
    pub fn agent_session_id(&self) -> &str {
        &self.agent_session_id
    }

    /// 知らせを受けた後の活動。
    pub fn activity(&self) -> AgentSessionActivity {
        self.activity
    }
}

/// 親が応答を正常に終えた通知（Stop）を受けた後の、1 つの AgentSession の進み具合の候補。
///
/// 作るのは [`ConversationProgresses::stopped`] だけである。どの AgentSession の、どの進み具合から
/// 作ったかを持つ。
/// この値のままでは、持っている進み具合を替えられない。実行木が、この候補と一緒に Stop を受け付けて
/// （`WorkflowExecution::record_provider_stop`）、受け付けた Stop（`ReceivedProviderStop`）に持たせる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationAfterStop {
    agent_session_id: String,
    /// 候補のもとにした進み具合の番号。覚えていない AgentSession から作ったときは None である。
    base: Option<u64>,
    next: ConversationProgress,
    activity: AgentSessionActivity,
}

impl ConversationAfterStop {
    /// Stop を受けた AgentSession の ID。
    pub fn agent_session_id(&self) -> &str {
        &self.agent_session_id
    }

    /// Stop を受けた後の活動。実行木が、Stop の事実に持たせる。
    pub fn activity(&self) -> AgentSessionActivity {
        self.activity
    }
}

impl ConversationProgresses {
    /// AgentSession `agent_session_id` を起こした。進み具合を、起こしたばかりの値
    /// （`ConversationProgress::launched`）にする。
    ///
    /// `initial_instruction_admitted` は、最初の指示を受け付けて起こしたかである。
    /// すでに覚えていれば、起こしたばかりの値に替える。
    pub fn launched(&mut self, agent_session_id: &str, initial_instruction_admitted: bool) {
        self.replace(
            agent_session_id.to_owned(),
            ConversationProgress::launched(initial_instruction_admitted),
        );
    }

    /// AgentSession `agent_session_id` の provider のプロセスが居なくなった
    /// （`ConversationProgress::process_exited`）。`runtime_generation` は、そのプロセスの、Terminal での
    /// 世代である。Terminal のプロセスを起こす前に止めた Session では、None である。
    ///
    /// 覚えていない AgentSession でも、覚えていない AgentSession の進み具合
    /// （`ConversationProgress::unremembered`）に受けさせて、覚える。サーバが再起動した後に起こし直した
    /// AgentSession は、最初の知らせを記録するまで、覚えていない。その間にプロセスが居なくなっても、
    /// 居なくなったプロセスの記録を、後から反映しないためである。
    /// 呼び出し側は、在る AgentSession だけを渡す。AgentSession が無くなったら、[`Self::forget`] を呼ぶ。
    pub fn process_exited(
        &mut self,
        agent_session_id: &str,
        runtime_generation: Option<TerminalRuntimeGeneration>,
    ) {
        let (id, mut progress) = match self.sessions.remove_entry(agent_session_id) {
            Some((id, session)) => (id, session.progress),
            None => (
                agent_session_id.to_owned(),
                ConversationProgress::unremembered(),
            ),
        };
        progress.process_exited(runtime_generation);
        self.replace(id, progress);
    }

    /// AgentSession `agent_session_id` が無くなった。進み具合を忘れる。
    pub fn forget(&mut self, agent_session_id: &str) {
        self.sessions.remove(agent_session_id);
    }

    /// AgentSession `agent_session_id` の Terminal の記録の版 `version` が、まだ反映し終えていない版か
    /// （`ConversationProgress::awaits`）。
    ///
    /// false なら、その版の記録は [`Self::read`] に渡しても候補にならない。呼び出し側は、記録の
    /// 本体も AgentSession も読まずに済ませられる。
    pub fn awaits_program_statuses(
        &self,
        agent_session_id: &str,
        version: TerminalProgramStatusesVersion,
    ) -> bool {
        self.sessions.get(agent_session_id).map_or_else(
            || ConversationProgress::unremembered().awaits(version),
            |s| s.progress.awaits(version),
        )
    }

    /// AgentSession `agent_session_id` の、会話の記録を読んで様子を決めるサブエージェント
    /// （`ConversationProgress::transcribed_subagents`）。
    pub fn transcribed_subagents(&self, agent_session_id: &str) -> Vec<TranscribedSubagent> {
        self.sessions
            .get(agent_session_id)
            .map(|s| s.progress.transcribed_subagents())
            .unwrap_or_default()
    }

    /// サブエージェントの応答の終わりを待っている（`ConversationProgress::awaits_subagents`）
    /// AgentSession の ID を、すべて返す。呼び出し側は、返った AgentSession のサブエージェントの会話の
    /// 記録を読み続ける。
    pub fn sessions_awaiting_subagents(&self) -> Vec<String> {
        self.sessions
            .iter()
            .filter(|(_, s)| s.progress.awaits_subagents())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// AgentSession `agent_session_id` の進み具合に、provider の hook の通知 `notice` を受けさせた候補を
    /// 作る。持っている進み具合は変えない。
    ///
    /// 持っている進み具合の複製に、通知を受けさせる（`ConversationProgress::notified`）。複製と、
    /// 返った活動を、1 つの候補にして返す。通知が進み具合を変えなかったときも、候補を返す。
    /// 候補が無いことで、通知が進み具合を変えなかったことを表さない。
    /// 通知をどう受けるかと、記録する活動は、`ConversationProgress` だけが決める。呼び出し側は、
    /// 通知を渡すだけである。
    pub fn notified(
        &self,
        agent_session_id: &str,
        notice: ConversationNotice,
    ) -> ConversationAdvance {
        let (base, mut next) = self.snapshot(agent_session_id);
        let activity = next.notified(notice);
        ConversationAdvance {
            agent_session_id: agent_session_id.to_owned(),
            base,
            next,
            activity,
        }
    }

    /// AgentSession `agent_session_id` の進み具合に、provider が書いた記録から読んだ様子 `reading` を
    /// 受けさせた候補を作る。持っている進み具合は変えない。
    ///
    /// 持っている進み具合の複製に、読んだ様子を受けさせる（`ConversationProgress::read`）。活動が
    /// 返ったら、複製と活動を 1 つの候補にして返す。None が返ったら、候補を作らずに None を返す。
    /// None は、読んだ様子が新しくなかったことだけを表す。AgentSession が在るかは表さない。
    /// サブエージェントの応答の様子（`ConversationReading::SubagentTurns`）が、覚えている様子を 1 つも
    /// 変えないとき（`ConversationProgress::subagent_turns_change`）は、進み具合を複製せずに None を返す。
    /// 覚えていない AgentSession でも、None を返す。
    /// 読んだ様子をどう受けるかと、記録する活動は、`ConversationProgress` だけが決める。
    pub fn read(
        &self,
        agent_session_id: &str,
        reading: ConversationReading<'_>,
    ) -> Option<ConversationAdvance> {
        if let ConversationReading::SubagentTurns { turns } = &reading {
            if !self
                .sessions
                .get(agent_session_id)?
                .progress
                .subagent_turns_change(turns)
            {
                return None;
            }
        }
        let (base, mut next) = self.snapshot(agent_session_id);
        let activity = next.read(reading)?;
        Some(ConversationAdvance {
            agent_session_id: agent_session_id.to_owned(),
            base,
            next,
            activity,
        })
    }

    /// AgentSession `agent_session_id` の進み具合に、親が応答を正常に終えた通知（Stop）を受けさせた
    /// 候補を作る（`ConversationProgress::stopped`）。持っている進み具合は変えない。
    ///
    /// 呼び出し側は、候補を Stop と一緒に実行木へ渡す（`WorkflowExecution::record_provider_stop`）。
    /// 実行木が Stop を受け付けて記録したら、受け付けた Stop を [`Self::stop_received`] に渡す。
    /// 受け付けなかったら、候補は残らない。
    pub fn stopped(
        &self,
        agent_session_id: &str,
        statuses_before_stop: Option<&TerminalProgramStatuses>,
        background_work: BackgroundWorkAtStop,
    ) -> ConversationAfterStop {
        let (base, mut next) = self.snapshot(agent_session_id);
        let activity = next.stopped(statuses_before_stop, background_work);
        ConversationAfterStop {
            agent_session_id: agent_session_id.to_owned(),
            base,
            next,
            activity,
        }
    }

    /// 実行木が Stop `stop` を受け付けた。持っている進み具合を、`stop` が持つ候補
    /// （`ReceivedProviderStop::into_conversation_after_stop`）に替える。替えたかを返す。
    ///
    /// 替えるのは、候補の AgentSession の進み具合が、候補のもとにした進み具合のままのときだけである。
    /// 候補を作った後で、その AgentSession の進み具合が替わっていたとき、忘れられていたとき、
    /// 起こし直されていたときは、何も変えずに false を返す。同じ Stop を 2 回渡されたときも、2 回目は
    /// false を返す。
    pub fn stop_received(&mut self, stop: ReceivedProviderStop) -> bool {
        let current = self.revision(stop.agent_session_id());
        let candidate = stop.into_conversation_after_stop();
        self.apply(
            current,
            candidate.base,
            candidate.agent_session_id,
            candidate.next,
        )
    }

    /// 活動の観測を記録し終えた候補 `recorded` に、持っている進み具合を替える
    /// （`RecordedConversationAdvance::into_advance`）。替えたかを返す。
    ///
    /// 替えるのは、候補の AgentSession の進み具合が、候補のもとにした進み具合のままのときだけである。
    /// 候補を作った後で、その AgentSession の進み具合が替わっていたとき、忘れられていたとき、
    /// 起こし直されていたときは、何も変えずに false を返す。古い候補で、後から受けた知らせを消さない。
    pub fn settle(&mut self, recorded: RecordedConversationAdvance) -> bool {
        let candidate = recorded.into_advance();
        self.apply(
            self.revision(candidate.agent_session_id()),
            candidate.base,
            candidate.agent_session_id,
            candidate.next,
        )
    }

    fn snapshot(&self, id: &str) -> (Option<u64>, ConversationProgress) {
        match self.sessions.get(id) {
            Some(session) => (Some(session.revision), session.progress.clone()),
            None => (None, ConversationProgress::unremembered()),
        }
    }

    fn revision(&self, id: &str) -> Option<u64> {
        self.sessions.get(id).map(|s| s.revision)
    }

    fn apply(
        &mut self,
        current: Option<u64>,
        base: Option<u64>,
        id: String,
        progress: ConversationProgress,
    ) -> bool {
        if current != base {
            return false;
        }
        self.replace(id, progress);
        true
    }

    fn replace(&mut self, id: String, progress: ConversationProgress) {
        self.sessions.insert(
            id,
            RememberedConversation {
                progress,
                revision: self.next_revision,
            },
        );
        self.next_revision += 1;
    }
}

#[cfg(test)]
#[path = "conversation_progresses_test.rs"]
mod conversation_progresses_tests;
