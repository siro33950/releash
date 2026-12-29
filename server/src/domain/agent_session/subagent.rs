use crate::domain::provider_lifecycle::ProviderKind;

/// サブエージェントを、1 つの AgentSession の中で見分ける ID。
///
/// サブエージェントは、provider が親（Session の会話そのもの）から起こして、親とは別に動かす
/// エージェントである。ID は、provider が hook の通知に入れる値（`agent_id`）である。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubagentId(String);

/// サブエージェントの ID として使えない値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidSubagentId;

impl std::fmt::Display for InvalidSubagentId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("subagent id is invalid")
    }
}

impl std::error::Error for InvalidSubagentId {}

impl SubagentId {
    /// ID の長さの上限（バイト数）。
    pub const MAX_LEN: usize = 128;

    /// provider が通知に入れた `agent_id` から、ID を作る。
    ///
    /// 空のとき、空白だけのとき、`MAX_LEN` より長いときは、`InvalidSubagentId` で失敗する。
    /// 値は、provider が入れたまま持つ。前後の空白も取り除かない。
    pub fn parse(agent_id: &str) -> Result<Self, InvalidSubagentId> {
        if agent_id.len() > Self::MAX_LEN {
            return Err(InvalidSubagentId);
        }
        let id = Self(agent_id.to_owned());
        if id.as_str().trim().is_empty() {
            return Err(InvalidSubagentId);
        }
        Ok(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// サブエージェントについて、provider の hook の通知が知らせたこと。
///
/// どの通知を Session に反映するかは、provider ごとに
/// `ProviderPayloadInterpretation::subagent` が決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentNotice {
    /// サブエージェントが起こされた。`transcript_ref` は、そのサブエージェントの会話の記録への参照である。
    Started { transcript_ref: String },
    /// サブエージェントが、tool の実行について、利用者の許可を求めた。
    AwaitsPermission,
    /// サブエージェントの作業が進んだ。サブエージェントが tool を実行する前と、実行した後に届く。
    Progressed,
    /// サブエージェントが応答を終えた。
    Stopped,
}

/// サブエージェントの会話の記録から分かる、サブエージェントの応答の様子。
///
/// 会話の記録は provider が書く。読むのは `ProviderSubagentTranscriptReader` である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubagentTurn {
    /// 応答の途中である。記録にある最後の応答が、始まったまま終わっていない。
    Running,
    /// 応答の途中ではない。記録にある最後の応答が、正常、エラー、中断のどれかで終わっている。
    Ended,
}

/// provider が、親の応答が終わった後も動かし続ける、背景の作業の種類。
///
/// Stop の通知が知らせる。通知の中の表し方は、provider の通知を読む側が、この値に変える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundTaskKind {
    /// サブエージェント。
    Subagent,
    /// Claude の workflow（Claude Code が背景で動かす、複数のエージェントの実行）。
    ProviderWorkflow,
    /// ほかの作業。背景の shell、monitor、teammate、cloud session、MCP task と、知らない種類である。
    Other,
}

/// 親が応答を正常に終えた時点の、背景の作業。Stop の通知から決める。
///
/// 動作中として扱うのは、サブエージェントと、Claude の workflow だけである。ほかの種類の作業は、
/// 動作中として扱わない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundWorkAtStop {
    /// Stop の通知は、背景の作業を知らせない。動作中のサブエージェントが在るかは、サブエージェントの
    /// 会話の記録から決める（`ConversationProgress::subagent_turns_observed`）。
    NotReported,
    /// Stop の通知が、背景の作業を知らせた。`running` は、その時点で、動作中のサブエージェントか
    /// Claude の workflow が 1 つでも在ったかである。
    Reported { running: bool },
}

impl BackgroundWorkAtStop {
    /// `provider` の Stop の通知が知らせた、動作中の背景の作業の種類の一覧 `tasks` から決める。
    ///
    /// 通知が一覧を持たないときは、空で渡す。
    /// `provider` の背景の作業の決め方（`ProviderKind::background_work_source`）ごとに、次のとおりに
    /// 決める。provider の種類では分けない。
    /// - `StopNotification`: `Reported` である。`running` は、`tasks` に `Subagent` か `ProviderWorkflow` が
    ///   1 つでも在れば true、無ければ false である。`Other` は数えない。一覧を持たない版の通知
    ///   （Claude の 2.1.145 より前）は、`running` が false になる。
    /// - `SubagentTranscript`: `NotReported` である。`tasks` は使わない。
    pub fn at_stop(provider: ProviderKind, tasks: &[BackgroundTaskKind]) -> Self {
        use crate::domain::provider_lifecycle::BackgroundWorkSource;
        match provider.background_work_source() {
            BackgroundWorkSource::StopNotification => Self::Reported {
                running: tasks.iter().any(|task| {
                    matches!(
                        task,
                        BackgroundTaskKind::Subagent | BackgroundTaskKind::ProviderWorkflow
                    )
                }),
            },
            BackgroundWorkSource::SubagentTranscript => Self::NotReported,
        }
    }
}

/// サブエージェントの会話の記録から、応答の様子を読む。
///
/// Codex のサブエージェントは、エラーで終えたときと、中断されたときに、hook の通知を出さない。
/// 親が続きの入力を渡して始めた 2 回目以降の応答も、開始の通知を出さない。応答の開始と終わりが
/// どちらも残るのは、サブエージェントの会話の記録だけである。
#[async_trait::async_trait]
pub(crate) trait ProviderSubagentTranscriptReader: Send + Sync {
    /// `provider` のサブエージェントの会話の記録 `transcript_ref` から、いまの応答の様子を返す。
    ///
    /// 読むのは、背景の作業の決め方（`ProviderKind::background_work_source`）が `SubagentTranscript` の
    /// provider の記録だけである。ほかの provider では、記録を読まずに None を返す。実装は、この判定を
    /// provider の種類で書かない。
    /// 記録にある応答の開始と終わり（正常、エラー、中断）のうち、最後のものが開始なら `Running`、
    /// 終わりなら `Ended` を返す。返すのは、呼び出した時点で書き終わっている行を、末尾まで読んだ
    /// 結果である。記録が大きいことを、失敗にも、途中までの様子にもしない。呼び出し側は、返った様子を
    /// いまの様子として扱い、続きを読むための呼び出しを重ねない。
    /// 応答の開始とも終わりとも読み取れない行は、読み飛ばす。形式を読み取れない行と、長い行も
    /// 同じである。その行の後に書かれた応答の開始と終わりを、読めなくしない。
    /// 記録に、応答の開始も終わりも、まだ 1 件も無いときは、None を返す。記録がまだ作られていない
    /// ときも、None を返す。provider は、サブエージェントを起こした通知を出した後で、記録を書き始める。
    /// 呼び出し側は、None のとき、前に分かっていた様子を変えない。
    /// 記録を読み取れないとき（開けない、読み取りが失敗する）は、技術的な失敗を返す。
    /// 実装は、応答の開始と終わりのほかは読み取らない。会話の本文を、返す値にも、失敗にも、ログにも
    /// 出さない。
    async fn current_turn(
        &self,
        provider: ProviderKind,
        transcript_ref: &str,
    ) -> Result<Option<SubagentTurn>, crate::domain::failure::TechnicalFailure>;
}

#[cfg(test)]
#[path = "subagent_test.rs"]
mod subagent_tests;
