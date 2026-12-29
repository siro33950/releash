use std::collections::BTreeMap;

use crate::domain::agent_session::{
    AgentSessionActivity, BackgroundWorkAtStop, SubagentId, SubagentNotice, SubagentTurn,
};
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::terminal_surface::entities::TerminalProgramStatuses;
use crate::domain::terminal_surface::{TerminalProgramStatusesVersion, TerminalRuntimeGeneration};

/// 1 つの AgentSession の会話について、provider の知らせから分かっている進み具合。
///
/// 持つのは、親（Session の会話そのもの）の応答の様子、サブエージェントごとの様子、provider が
/// Terminal に知らせている状態の記録のうち反映し終えた版と、その版に `Blocked` の記録が在ったかと、
/// 居なくなったことを受けた Terminal のプロセスの世代である。
/// provider の知らせ（hook の通知、Terminal の記録、サブエージェントの会話の記録）から AgentSession の
/// 活動を決める規則は、この型だけが持つ（[`Self::activity`]）。記録した事実から、いまの活動を導くのは
/// `SessionActivity` である。`SessionActivity` は、活動を決め直さない。
///
/// 値を作るのも、持つのも、知らせを受けさせるのも、`ConversationProgresses` だけである。値を作る操作と、
/// 知らせを受ける操作（[`Self::notified`]、[`Self::read`]、[`Self::stopped`]）は、この型を持つ module の
/// 外に公開しない。外からは、hook の通知を値（[`ConversationNotice`]）で
/// `ConversationProgresses::notified` に渡し、記録から読んだ様子を値（[`ConversationReading`]）で
/// `ConversationProgresses::read` に渡す。
/// 進めた後の進み具合と、記録する活動は、`ConversationProgresses` が 1 つの候補にして返す。
/// 進み具合だけを進める手段も、進めた値を残す手段も、記録する活動を外で決める手段も無い。
/// 値は保存しない。サーバが再起動すると無くなる。Terminal のプロセスと記録も、サーバの再起動で
/// 無くなる。保存した活動は、最後に記録した活動のまま残る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationProgress {
    parent: ParentResponse,
    subagents: BTreeMap<SubagentId, ObservedSubagent>,
    /// 最後に反映した Terminal の記録に、状態が `Blocked` の記録が在ったか。
    blocked: bool,
    /// 反映し終えた Terminal の記録の版。
    reflected: Option<TerminalProgramStatusesVersion>,
    /// 居なくなったことを受けた（[`Self::process_exited`]）Terminal のプロセスの世代。
    exited: Option<TerminalRuntimeGeneration>,
}

/// AgentSession の会話について、provider の hook の通知が知らせたこと。
///
/// `ConversationProgresses::notified` に渡す。通知は、届くたびに 1 件の活動の観測である。会話の
/// 進み具合を変えない通知でも、受けた後の活動を記録する先（AgentSession）に観測させる。
/// 親が応答を正常に終えた通知（Stop）は、ここには無い。Stop は、`ConversationProgresses::stopped` で
/// 受ける。
#[derive(Debug)]
pub enum ConversationNotice {
    /// 親の活動。
    ParentActivity(AgentSessionActivity),
    /// サブエージェント `subagent` についての通知 `notice`。
    Subagent {
        subagent: SubagentId,
        notice: SubagentNotice,
    },
}

/// AgentSession の会話について、provider が書いた記録から読んだ、いまの様子。
///
/// `ConversationProgresses::read` に渡す。記録は、provider が知らせなくても読める。前に読んだときと
/// 同じ様子を読んだだけなら、新しい活動の観測ではない。
#[derive(Debug)]
pub enum ConversationReading<'a> {
    /// provider が `provider` の AgentSession の、Terminal の記録 `statuses`。
    ProgramStatuses {
        provider: ProviderKind,
        statuses: &'a TerminalProgramStatuses,
    },
    /// サブエージェントの会話の記録から、1 回の読み取りで読めた、応答の様子の組 `turns`。1 件は、
    /// サブエージェントの ID と、その会話の記録から読んだ応答の様子である。読めたものを、まとめて渡す。
    SubagentTurns {
        turns: &'a [(SubagentId, SubagentTurn)],
    },
}

/// 親の応答の様子。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ParentResponse {
    /// 次の指示を待っている。指示を渡さずに開いた Session の最初の様子である。応答をエラーで終えた後、
    /// 応答を中断された後も、これである。
    #[default]
    AwaitingInstruction,
    /// 最初の指示を受け付けていて、provider がまだ応答を始めていない。
    AwaitingFirstResponse,
    /// 応答の途中である。
    Responding,
    /// 親が、利用者の回答を待っている。hook の通知が知らせた、親の承認の要求である。
    AwaitingAnswer,
    /// 応答を正常に終えた。`background_work` は、その時点の背景の作業である。
    /// `root_working_count` は、その時点の Terminal の記録で、根の記録が `Working` になっていた回数
    /// （`RootWork::working_count`）である。Terminal の記録を読まずに終えたときは、0 である。
    EndedNormally {
        background_work: BackgroundWorkAtStop,
        root_working_count: u64,
    },
}

/// 覚えているサブエージェント 1 つ。
///
/// 覚えるのは、会話の記録を読むサブエージェントと、利用者の許可を待つサブエージェントの 2 種類である
/// （[`ConversationProgress::subagent_noticed`]）。1 つのサブエージェントが、両方になることは無い。
#[derive(Debug, Clone, PartialEq, Eq)]
enum ObservedSubagent {
    /// 会話の記録を読むサブエージェント。応答の途中かは、会話の記録から読んだ様子
    /// （[`ConversationProgress::subagent_turns_observed`]）だけで変わる。
    Transcribed {
        /// 会話の記録への参照。
        transcript_ref: String,
        /// 応答の途中か。
        running: bool,
    },
    /// 利用者の許可を待つサブエージェント。
    AwaitingPermission,
}

impl ObservedSubagent {
    fn after_turn(&self, turn: SubagentTurn) -> Option<Self> {
        let Self::Transcribed {
            transcript_ref,
            running,
        } = self
        else {
            return None;
        };
        let next = turn == SubagentTurn::Running;
        (*running != next).then(|| Self::Transcribed {
            transcript_ref: transcript_ref.clone(),
            running: next,
        })
    }

    fn ended(&self) -> bool {
        matches!(self, Self::Transcribed { running: false, .. })
    }
}

/// 会話の記録を読んで様子を決めるサブエージェント。[`ConversationProgress::transcribed_subagents`] が返す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscribedSubagent {
    id: SubagentId,
    transcript_ref: String,
}

impl TranscribedSubagent {
    pub fn id(&self) -> &SubagentId {
        &self.id
    }

    /// サブエージェントの会話の記録への参照。
    pub fn transcript_ref(&self) -> &str {
        &self.transcript_ref
    }
}

impl ConversationProgress {
    /// 覚えるサブエージェントの数の上限。
    pub const MAX_SUBAGENTS: usize = 256;

    /// 覚えていない AgentSession の進み具合を作る。
    ///
    /// 親は指示を待っていて、サブエージェントは無く、Terminal の記録は反映していない。活動は
    /// `AwaitingInstruction` である。
    pub(super) fn unremembered() -> Self {
        Self::launched(false)
    }

    /// 起こしたばかりの AgentSession の進み具合を作る。
    ///
    /// `initial_instruction_admitted` は、最初の指示を受け付けて起こしたかである。true なら、親は
    /// 最初の応答を待っている。false なら、親は指示を待っている。どちらも、サブエージェントは無く、
    /// Terminal の記録は反映していない。
    pub(super) fn launched(initial_instruction_admitted: bool) -> Self {
        Self {
            parent: if initial_instruction_admitted {
                ParentResponse::AwaitingFirstResponse
            } else {
                ParentResponse::AwaitingInstruction
            },
            subagents: BTreeMap::new(),
            blocked: false,
            reflected: None,
            exited: None,
        }
    }

    /// 起こしたばかりの AgentSession の活動。
    ///
    /// 起こしたばかりの進み具合（[`Self::launched`]）の活動（[`Self::activity`]）である。接続の事実から
    /// 活動を導く `SessionActivity::after_fact` が、この値を使う。
    pub fn activity_at_launch(initial_instruction_admitted: bool) -> AgentSessionActivity {
        Self::launched(initial_instruction_admitted).activity()
    }

    /// いまの進み具合から、活動を決める。
    ///
    /// 次の順に決める。
    /// 1. 最後に反映した Terminal の記録に `Blocked` の記録が在ったか、親が利用者の回答を待っているか、
    ///    利用者の許可を待つサブエージェントが 1 つでも在れば、`AwaitingAnswer`。親が応答の途中でも、
    ///    応答を終えた後でも同じである。
    /// 2. 親が最初の応答を待っているか、応答の途中なら、`Working`。
    /// 3. 親が応答を正常に終えていて、背景の作業が動作中なら、`Working`。背景の作業が動作中なのは、
    ///    次のどちらかのときである。
    ///    - Stop の通知が背景の作業を知らせていて（`BackgroundWorkAtStop::Reported`）、`running` が true。
    ///      その後でサブエージェントが終わっても、親が次の応答を終えるまで変わらない。Claude は、
    ///      サブエージェントが終わると、完了の通知で親の次の応答を始めるからである。
    ///    - Stop の通知が背景の作業を知らせず（`BackgroundWorkAtStop::NotReported`）、応答の途中の
    ///      サブエージェントが 1 つでも在る。
    /// 4. それ以外は、`AwaitingInstruction`。
    pub fn activity(&self) -> AgentSessionActivity {
        if self.blocked
            || self.parent == ParentResponse::AwaitingAnswer
            || self
                .subagents
                .values()
                .any(|s| matches!(s, ObservedSubagent::AwaitingPermission))
        {
            return AgentSessionActivity::AwaitingAnswer;
        }
        if matches!(
            self.parent,
            ParentResponse::AwaitingFirstResponse
                | ParentResponse::Responding
                | ParentResponse::EndedNormally {
                    background_work: BackgroundWorkAtStop::Reported { running: true },
                    ..
                }
        ) || self.awaits_subagents()
        {
            AgentSessionActivity::Working
        } else {
            AgentSessionActivity::AwaitingInstruction
        }
    }

    /// Terminal の記録の版 `version` が、まだ反映し終えていない版か。
    ///
    /// 次のどれかなら false を返す。
    /// - プロセスがまだ 1 件も知らせていない記録の版である（`TerminalProgramStatusesVersion::has_changed` が
    ///   false）。起こしたばかりのプロセスの Session は、プロセスが状態を知らせるまで、前の活動を保つ。
    /// - `version` が、反映し終えた版と同じである。
    /// - `version` を知らせたプロセスの世代（`TerminalProgramStatusesVersion::runtime_generation`）が、
    ///   居なくなったことを受けたプロセスの世代（[`Self::process_exited`]）と同じである。居なくなった
    ///   プロセスの記録は、まだ反映していない版でも、反映しない。次のプロセスの記録の版は、世代が
    ///   違うので、この条件に当たらない。
    ///
    /// false の版の記録は、[`Self::reflect`] に渡しても反映されない。
    pub(super) fn awaits(&self, version: TerminalProgramStatusesVersion) -> bool {
        version.has_changed()
            && self.reflected != Some(version)
            && self.exited != Some(version.runtime_generation())
    }

    /// hook の通知 `notice` を受ける。進み具合を進めて、受けた後の活動（[`Self::activity`]）を返す。
    ///
    /// 通知の種類ごとに、次の操作を 1 つ行い、その操作が返した活動を返す。
    /// - `ParentActivity`: [`Self::parent_observed`]
    /// - `Subagent`: [`Self::subagent_noticed`]
    ///
    /// 通知が進み具合を変えなかったときも、活動を返す。許可を待っていないサブエージェントの
    /// `Progressed` は、何も変えないが、いまの活動を返す。
    pub(super) fn notified(&mut self, notice: ConversationNotice) -> AgentSessionActivity {
        match notice {
            ConversationNotice::ParentActivity(activity) => self.parent_observed(activity),
            ConversationNotice::Subagent { subagent, notice } => {
                self.subagent_noticed(subagent, notice)
            }
        }
    }

    /// 記録から読んだ様子 `reading` を受ける。読んだ様子が新しければ、進み具合を進めて、受けた後の
    /// 活動を返す。新しくなければ、何も変えずに None を返す。
    ///
    /// 読んだ様子の種類ごとに、次の操作を 1 つ行い、その操作が返した値を返す。
    /// - `ProgramStatuses`: [`Self::reflect`]。None を返すのは、反映し終えた版の記録を読んだときである。
    /// - `SubagentTurns`: [`Self::subagent_turns_observed`]。None を返すのは、読んだ様子が、覚えている
    ///   サブエージェントの様子を 1 つも変えないときである。
    pub(super) fn read(
        &mut self,
        reading: ConversationReading<'_>,
    ) -> Option<AgentSessionActivity> {
        match reading {
            ConversationReading::ProgramStatuses { provider, statuses } => {
                self.reflect(provider, statuses)
            }
            ConversationReading::SubagentTurns { turns } => self.subagent_turns_observed(turns),
        }
    }

    /// provider が `provider` の AgentSession の Terminal の記録 `statuses` を反映する。
    ///
    /// 次の順に決める。
    /// 1. `statuses` の版が、まだ反映し終えていない版（[`Self::awaits`]）でなければ、何も変えずに None を
    ///    返す。記録の 1 つの版を反映するのは、1 回だけである。Stop を受けたときに無いことにした
    ///    `Blocked`（[`Self::stopped`]）を、同じ版を読み直して戻さないためである。居なくなったプロセスの
    ///    記録も、反映しない。
    /// 2. 反映し終えた版を、`statuses` の版に替える。`Blocked` の記録が在るか
    ///    （`TerminalProgramStatuses::has_blocked`）を覚える。どの provider でも覚える。Claude は、
    ///    起動時の確認画面（フォルダの信頼の確認など）で利用者を待つことを、hook の通知では知らせず、
    ///    Terminal にだけ知らせる。Codex は、表示していないサブエージェントの承認の要求を、表示中の
    ///    画面に出して、`Blocked` を知らせる。自動の審査に回した要求では知らせない。
    /// 3. `provider` の親の様子の決め方（`ProviderKind::activity_source`）が `ProgramStatus` なら、根の
    ///    記録の作業の進み（`TerminalProgramStatuses::root_work`）から、親の様子を次のとおりに決める。
    ///    - `NotStarted`: 変えない。最初の指示を受け付けて起こした Session の親は、最初の応答を
    ///      待ったままである。Codex は、最初の応答を始める前に `Idle` を知らせる。
    ///    - `InProgress`: 応答の途中にする。
    ///    - `Done`: 応答を正常に終えたことにする。背景の作業は `BackgroundWorkAtStop::NotReported` で、
    ///      覚える `Working` の回数は、いまの回数である。すでに応答を正常に終えていれば、覚える回数
    ///      だけを替える。
    ///    - `Error`: 指示を待っていることにする。応答の途中のサブエージェントが在っても同じである。
    ///    - `Unreported`: 指示を待っていることにする。`Done` も `Error` も知らせずに応答が終わるのは、
    ///      利用者が応答を中断したときである。応答の途中のサブエージェントが在っても同じである。
    ///
    ///    ただし、`InProgress` と `Unreported` では、親が応答を正常に終えていて、そのときに覚えた
    ///    `Working` の回数が、いまの回数（`RootWork::working_count`）と同じなら、親の様子を変えない。
    ///    Stop は、provider が `Done` を知らせる前に届く。回数が同じ記録は、Stop が終えた応答のもので
    ///    ある。その `Working` で、親は応答の途中に戻らない。根以外の記録だけが変わった版を反映した
    ///    ときも同じである。Codex が `Done` を挟まずに `Idle` を知らせても、Stop が終えた応答は、正常に
    ///    終えたままである。利用者が中断した応答には、Stop が届かない。
    ///
    ///    `HookNotification` なら、親の様子は変えない。
    /// 4. 進めた後の活動（[`Self::activity`]）を返す。
    ///
    /// 親の様子は、いまの記録と、応答を正常に終えたときに覚えた回数だけで決まる。途中の版を
    /// 読まなくても、知らせを 1 件ずつ反映したときと同じ様子になる。
    fn reflect(
        &mut self,
        provider: ProviderKind,
        statuses: &TerminalProgramStatuses,
    ) -> Option<AgentSessionActivity> {
        use crate::domain::terminal_surface::RootWorkState;
        if !self.awaits(statuses.version()) {
            return None;
        }
        self.reflected = Some(statuses.version());
        self.blocked = statuses.has_blocked();
        if provider.activity_source()
            == crate::domain::provider_lifecycle::ActivitySource::ProgramStatus
        {
            let work = statuses.root_work();
            let count = work.working_count();
            let already_stopped = matches!(
                self.parent,
                ParentResponse::EndedNormally { root_working_count, .. } if root_working_count == count
            );
            self.parent = match work.state() {
                RootWorkState::NotStarted => self.parent,
                RootWorkState::InProgress | RootWorkState::Unreported if already_stopped => {
                    self.parent
                }
                RootWorkState::InProgress => ParentResponse::Responding,
                RootWorkState::Done => ParentResponse::EndedNormally {
                    background_work: match self.parent {
                        ParentResponse::EndedNormally {
                            background_work, ..
                        } => background_work,
                        _ => BackgroundWorkAtStop::NotReported,
                    },
                    root_working_count: count,
                },
                RootWorkState::Error | RootWorkState::Unreported => {
                    ParentResponse::AwaitingInstruction
                }
            };
        }
        Some(self.activity())
    }

    /// hook の通知が知らせた、親の活動 `activity` を受ける。進めた後の活動（[`Self::activity`]）を返す。
    ///
    /// 親の様子を、次のとおりに進める。
    /// - `Working`（利用者の入力、tool の実行の前後）: 応答の途中にする。
    /// - `AwaitingAnswer`（承認の要求）: 利用者の回答を待っていることにする。
    /// - `AwaitingInstruction`（応答をエラーで終えた通知）: 指示を待っていることにする。応答の途中の
    ///   サブエージェントが在っても、背景の作業が動作中でも同じである。
    ///
    /// サブエージェントの様子は変えない。返す活動は、`activity` と違うことがある。利用者の許可を待つ
    /// サブエージェントが在る間は、親が tool を実行しても、`AwaitingAnswer` を返す。
    fn parent_observed(&mut self, activity: AgentSessionActivity) -> AgentSessionActivity {
        self.parent = match activity {
            AgentSessionActivity::Working => ParentResponse::Responding,
            AgentSessionActivity::AwaitingAnswer => ParentResponse::AwaitingAnswer,
            AgentSessionActivity::AwaitingInstruction => ParentResponse::AwaitingInstruction,
        };
        self.activity()
    }

    /// 親が応答を正常に終えた通知（Stop）を受ける。進めた後の活動（[`Self::activity`]）を返す。
    ///
    /// `statuses_before_stop` は、Stop を記録する前に読んだ Terminal の記録である。読めなかったときは
    /// None である。`background_work` は、Stop の通知から決めた背景の作業である。
    /// - 親の様子を、応答を正常に終えたことにする。背景の作業は `background_work` で、覚える
    ///   `Working` の回数は、`statuses_before_stop` の回数（`RootWork::working_count`）である。
    ///   `statuses_before_stop` が無ければ、0 である。Stop の通知が届くのは、provider が応答を正常に
    ///   終えたときだけである。エラーで終えたときと、利用者が中断したときは届かない。
    /// - `statuses_before_stop` が在れば、その版を、反映し終えた版にする。その版を Stop の後で
    ///   読み直しても、[`Self::reflect`] は反映しない。Stop を記録した後に変わった記録は、版が違うので、
    ///   反映する。
    /// - `Blocked` の記録が在ったかを、次のとおりに決める。応答の途中か、利用者の許可を待つ
    ///   サブエージェントが 1 つでも在れば、`statuses_before_stop` に `Blocked` の記録が在るか
    ///   （`TerminalProgramStatuses::has_blocked`）に替える。`statuses_before_stop` が無ければ、変えない。
    ///   サブエージェントが在る間の `Blocked` は、サブエージェントの承認の画面のものでありうる。
    ///   その画面は、親が応答を終えても残る。応答の途中のサブエージェントも、利用者の許可を待つ
    ///   サブエージェントも無ければ、`Blocked` の記録は無かったことにする。親が応答を終えたとき、
    ///   親の承認の画面は残っていない。Stop の前に読んだ `Blocked` は、まだ読んでいない知らせで
    ///   消える。
    ///
    /// サブエージェントの様子は変えない。応答の途中のサブエージェントと、利用者の許可を待つ
    /// サブエージェントは、親が応答を終えても残る。
    pub(super) fn stopped(
        &mut self,
        statuses_before_stop: Option<&TerminalProgramStatuses>,
        background_work: BackgroundWorkAtStop,
    ) -> AgentSessionActivity {
        self.parent = ParentResponse::EndedNormally {
            background_work,
            root_working_count: statuses_before_stop.map_or(0, |s| s.root_work().working_count()),
        };
        if let Some(statuses) = statuses_before_stop {
            self.reflected = Some(statuses.version());
            self.blocked = statuses.has_blocked();
        }
        if self.subagents.values().all(ObservedSubagent::ended) {
            self.blocked = false;
        }
        self.activity()
    }

    /// サブエージェント `subagent` についての通知 `notice` を受ける。進めた後の活動
    /// （[`Self::activity`]）を返す。
    ///
    /// - `Started`: そのサブエージェントを、会話の記録を読むサブエージェントとして、通知が持つ参照と
    ///   一緒に、応答の途中として覚える。
    /// - `AwaitsPermission`: そのサブエージェントを、利用者の許可を待つサブエージェントとして覚える。
    /// - `Progressed`、`Stopped`: そのサブエージェントを、利用者の許可を待つサブエージェントとして
    ///   覚えていれば、忘れる。それ以外は、何も変えない。利用者が答えた後、サブエージェントが次に
    ///   tool を実行する前か後の通知か、応答を終えた通知で、待ちが終わったと分かる。会話の記録を読む
    ///   サブエージェントの様子は、会話の記録から読んだ様子（[`Self::subagent_turns_observed`]）だけで
    ///   変わる。
    ///
    /// `Started` と `AwaitsPermission` で、そのサブエージェントをすでに覚えていれば、覚えていた内容を、
    /// 新しい内容に替える。覚えていなくて、覚えている数が `MAX_SUBAGENTS` に達していれば、会話の記録を
    /// 読むサブエージェントのうち、応答の途中でないものを 1 つ忘れてから覚える。忘れられるものが
    /// 無ければ、新しいサブエージェントを覚えない。
    /// 親の様子は変えない。
    fn subagent_noticed(
        &mut self,
        subagent: SubagentId,
        notice: SubagentNotice,
    ) -> AgentSessionActivity {
        let agent = match notice {
            SubagentNotice::Started { transcript_ref } => ObservedSubagent::Transcribed {
                transcript_ref,
                running: true,
            },
            SubagentNotice::AwaitsPermission => ObservedSubagent::AwaitingPermission,
            SubagentNotice::Stopped | SubagentNotice::Progressed => {
                if matches!(
                    self.subagents.get(&subagent),
                    Some(ObservedSubagent::AwaitingPermission)
                ) {
                    self.subagents.remove(&subagent);
                }
                return self.activity();
            }
        };
        if self.subagents.len() == Self::MAX_SUBAGENTS && !self.subagents.contains_key(&subagent) {
            let Some(ended) = self
                .subagents
                .iter()
                .find_map(|(id, s)| s.ended().then(|| id.clone()))
            else {
                return self.activity();
            };
            self.subagents.remove(&ended);
        }
        self.subagents.insert(subagent, agent);
        self.activity()
    }

    /// 会話の記録を読むサブエージェントを、すべて返す。
    ///
    /// 応答の途中でないものも返す。親が続きの入力を渡すと、同じサブエージェントが次の応答を始めるから
    /// である。利用者の許可を待つサブエージェントは返さない。
    pub(super) fn transcribed_subagents(&self) -> Vec<TranscribedSubagent> {
        self.subagents
            .iter()
            .filter_map(|(id, agent)| match agent {
                ObservedSubagent::Transcribed { transcript_ref, .. } => Some(TranscribedSubagent {
                    id: id.clone(),
                    transcript_ref: transcript_ref.clone(),
                }),
                ObservedSubagent::AwaitingPermission => None,
            })
            .collect()
    }

    /// サブエージェントの応答の終わりを待っているか。
    ///
    /// 親が応答を正常に終えていて、Stop の通知が背景の作業を知らせておらず
    /// （`BackgroundWorkAtStop::NotReported`）、会話の記録を読むサブエージェントに、応答の途中の
    /// ものが 1 つでも在れば、true を返す。この間、活動が `AwaitingInstruction` になるかは、
    /// サブエージェントの会話の記録だけで決まる。
    pub(super) fn awaits_subagents(&self) -> bool {
        matches!(
            self.parent,
            ParentResponse::EndedNormally {
                background_work: BackgroundWorkAtStop::NotReported,
                ..
            }
        ) && self
            .subagents
            .values()
            .any(|s| matches!(s, ObservedSubagent::Transcribed { running: true, .. }))
    }

    /// サブエージェントの会話の記録から読んだ、応答の様子の組 `turns` を、まとめて受ける。
    ///
    /// `turns` の 1 件は、サブエージェントの ID と、その会話の記録から読んだ応答の様子である。
    /// 会話の記録を読むサブエージェントとして覚えているものだけ、様子を替える。`Running` は応答の途中、
    /// `Ended` は応答の途中でないことにする。覚えていないサブエージェントと、利用者の許可を待つ
    /// サブエージェントは、変えない。
    /// 様子が 1 つも変わらなければ、None を返す。1 つでも変われば、`turns` をすべて受けた後の活動
    /// （[`Self::activity`]）を、1 回だけ返す。`turns` は、同じ時点の様子として扱う。途中まで受けた
    /// 時点の活動は作らない。あるサブエージェントが応答を終え、別のサブエージェントが応答を始めて
    /// いたときに、受ける順で、応答の途中のサブエージェントが無い活動を作らないためである。
    fn subagent_turns_observed(
        &mut self,
        turns: &[(SubagentId, SubagentTurn)],
    ) -> Option<AgentSessionActivity> {
        let mut changed = false;
        for (id, turn) in turns {
            let Some(agent) = self.subagents.get_mut(id) else {
                continue;
            };
            if let Some(next) = agent.after_turn(*turn) {
                *agent = next;
                changed = true;
            }
        }
        changed.then(|| self.activity())
    }

    /// `turns` を受けると（[`Self::subagent_turns_observed`]）、覚えているサブエージェントの様子が
    /// 1 つでも変わるか。何も変えずに答える。
    pub(super) fn subagent_turns_change(&self, turns: &[(SubagentId, SubagentTurn)]) -> bool {
        turns.iter().any(|(id, turn)| {
            self.subagents
                .get(id)
                .and_then(|agent| agent.after_turn(*turn))
                .is_some()
        })
    }

    /// provider のプロセスが居なくなった。`runtime_generation` は、そのプロセスの、Terminal での世代で
    /// ある。Terminal のプロセスを起こす前に止めた Session では、None である。
    ///
    /// サブエージェントをすべて忘れ、親の様子を、指示を待っていることにする。サブエージェントは、
    /// 親のプロセスの中で動くので、プロセスと一緒に居なくなる。
    /// `runtime_generation` が Some なら、その世代を、居なくなったことを受けたプロセスの世代として
    /// 覚える。None なら、覚えている世代を変えない。覚えた世代のプロセスの記録は、これ以降、まだ反映して
    /// いない版でも、反映しない（[`Self::awaits`]）。Terminal は、プロセスが最後に知らせた記録を残す。
    /// サブエージェントを忘れた後でその記録を反映すると、同じ記録から、居なくなる前とは違う活動が決まる。
    /// 記録を読む側は、プロセスが居なくなった後の読み取りを、選り分けなくてよい。
    /// 反映し終えた Terminal の記録の版と、`Blocked` の記録が在ったかは変えない。
    /// 活動は返さない。プロセスが居なくなる前に記録した活動は、変えない。行の分類が、居なくなる前の
    /// 活動から色を決めるからである。
    pub(super) fn process_exited(&mut self, runtime_generation: Option<TerminalRuntimeGeneration>) {
        self.parent = ParentResponse::AwaitingInstruction;
        self.subagents.clear();
        self.exited = runtime_generation.or(self.exited);
    }
}

#[cfg(test)]
#[path = "conversation_progress_test.rs"]
mod conversation_progress_tests;
