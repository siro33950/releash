use super::{
    ProviderKind, ProviderLifecycleInputError, ProviderLifecycleScope, ProviderLifecycleSignal,
};
use crate::domain::agent_session::{
    AgentSessionActivity, BackgroundTaskKind, BackgroundWorkAtStop, SubagentId, SubagentNotice,
};

/// provider の通知を、Session に反映するかで分けたもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderPayloadInterpretation {
    /// Session に反映する通知。
    Signal(ProviderLifecycleSignal),
    /// 親が応答を正常に終えた通知（Stop）。Session に反映する。`signal` は Stop の signal、
    /// `background_work` は、その時点の背景の作業である。
    Stop {
        signal: ProviderLifecycleSignal,
        background_work: BackgroundWorkAtStop,
    },
    /// Session に反映する、サブエージェント `subagent` の通知。
    SubagentNoticed {
        subagent: SubagentId,
        notice: SubagentNotice,
    },
    /// Session に反映しない、サブエージェントの通知。
    Subagent,
    /// 会話の記録への参照を持たない、Codex の開始通知。Session に反映しない。
    SessionStartWithoutTranscript,
    /// 活動を hook の通知から決めない provider の、活動を表す通知。Session に反映しない。
    HookActivityNotUsed,
}

impl ProviderPayloadInterpretation {
    /// 開始通知を Session に反映するかを決める。
    ///
    /// 開始の signal を [`ProviderLifecycleSignal::session_started`] で作り、`Signal` で返す。
    /// signal が `MissingTranscript` で作れないときは、通知を失敗にせず、
    /// `SessionStartWithoutTranscript` を返す。会話を保存しないスレッドの開始通知は、provider の正常な通知である。
    /// ほかの失敗は、そのまま返す。
    pub fn session_start(
        binding_id: impl Into<String>,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        provider_session_id: impl Into<String>,
        transcript_ref: Option<&str>,
    ) -> Result<Self, ProviderLifecycleInputError> {
        match ProviderLifecycleSignal::session_started(
            binding_id,
            provider,
            scope,
            provider_session_id,
            transcript_ref,
        ) {
            Ok(signal) => Ok(Self::Signal(signal)),
            Err(ProviderLifecycleInputError::MissingTranscript) => {
                Ok(Self::SessionStartWithoutTranscript)
            }
            Err(error) => Err(error),
        }
    }

    /// Stop の通知の解釈を作る。
    ///
    /// Stop の signal を [`ProviderLifecycleSignal::stop_observed`] で作り、背景の作業を
    /// `BackgroundWorkAtStop::at_stop` で決めて、`Stop` で返す。signal を作れないときは、その失敗を返す。
    /// `background_tasks` には、通知が知らせた、動作中の背景の作業の種類の一覧を渡す。通知が一覧を
    /// 持たないときは、空で渡す。
    pub fn stop(
        binding_id: impl Into<String>,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        provider_session_id: impl Into<String>,
        transcript_ref: Option<&str>,
        background_tasks: &[BackgroundTaskKind],
    ) -> Result<Self, ProviderLifecycleInputError> {
        Ok(Self::Stop {
            signal: ProviderLifecycleSignal::stop_observed(
                binding_id,
                provider,
                scope,
                provider_session_id,
                transcript_ref,
            )?,
            background_work: BackgroundWorkAtStop::at_stop(provider, background_tasks),
        })
    }

    /// サブエージェントの通知（`agent_id` を持つ通知）を Session に反映するかを決める。
    ///
    /// `agent_id` は、通知が持つサブエージェントの ID、`notice` は、通知が知らせたことである。
    /// 反映する通知は `SubagentNoticed` で、反映しない通知は `Subagent` で返す。反映しない通知は、
    /// 失敗にしない。
    /// 反映するかは、`notice` ごとに、`provider` の決め方で決める。provider の種類では分けない。
    /// - `AwaitsPermission`、`Progressed`、`Stopped`: サブエージェントが利用者の許可を待っているかの
    ///   決め方（`ProviderKind::activity_source`）が `HookNotification` のときだけ、反映する。
    ///   `ProgramStatus` の provider では、利用者を待っているかは、provider が Terminal に知らせる状態に
    ///   だけ現れる。
    /// - `Started`: 背景の作業の決め方（`ProviderKind::background_work_source`）が `SubagentTranscript` の
    ///   ときだけ、反映する。サブエージェントが応答の途中かは、`Started` が持つ会話の記録から決める。
    ///   `StopNotification` の provider の背景の作業は、Stop の通知が知らせる
    ///   （`BackgroundWorkAtStop::at_stop`）。
    ///
    /// 反映する通知の `agent_id` が ID として使えないとき（`SubagentId::parse`）は、`InvalidSubagentId` で
    /// 失敗する。反映する `Started` の `transcript_ref` が空のときは、`Empty("transcript_ref")` で失敗する。
    pub fn subagent(
        provider: ProviderKind,
        agent_id: &str,
        notice: SubagentNotice,
    ) -> Result<Self, ProviderLifecycleInputError> {
        let reflect = match notice {
            SubagentNotice::Started { .. } => {
                provider.background_work_source() == super::BackgroundWorkSource::SubagentTranscript
            }
            SubagentNotice::AwaitsPermission
            | SubagentNotice::Progressed
            | SubagentNotice::Stopped => {
                provider.activity_source() == super::ActivitySource::HookNotification
            }
        };
        if !reflect {
            return Ok(Self::Subagent);
        }
        let subagent = SubagentId::parse(agent_id).map_err(
            |crate::domain::agent_session::InvalidSubagentId| {
                ProviderLifecycleInputError::InvalidSubagentId
            },
        )?;
        if matches!(&notice,SubagentNotice::Started{transcript_ref} if transcript_ref.trim().is_empty())
        {
            return Err(ProviderLifecycleInputError::Empty("transcript_ref"));
        }
        Ok(Self::SubagentNoticed { subagent, notice })
    }

    /// 活動を表す通知（利用者の入力、tool の実行の前後、承認の要求）を Session に反映するかを決める。
    ///
    /// `activity` は、通知が表す活動である。
    /// provider の活動の決め方（`ProviderKind::activity_source`）が `HookNotification` のときは、
    /// 活動の signal を [`ProviderLifecycleSignal::activity_observed`] で作り、`Signal` で返す。
    /// signal を作れないときは、その失敗を返す。
    /// `ProgramStatus` のときは、signal を作らず、`HookActivityNotUsed` を返す。通知は失敗にしない。
    /// その provider の通知は、どの活動を表していても、Session の活動を変えない。
    pub fn activity(
        binding_id: impl Into<String>,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        provider_session_id: impl Into<String>,
        transcript_ref: Option<&str>,
        activity: AgentSessionActivity,
    ) -> Result<Self, ProviderLifecycleInputError> {
        match provider.activity_source() {
            super::ActivitySource::HookNotification => ProviderLifecycleSignal::activity_observed(
                binding_id,
                provider,
                scope,
                provider_session_id,
                transcript_ref,
                activity,
            )
            .map(Self::Signal),
            super::ActivitySource::ProgramStatus => Ok(Self::HookActivityNotUsed),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderPayloadError {
    InvalidPayload,
    UnsupportedEvent(String),
    InvalidSignal(ProviderLifecycleInputError),
}
impl std::fmt::Display for ProviderPayloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPayload => f.write_str("Provider lifecycle payload is invalid"),
            Self::UnsupportedEvent(event) => {
                write!(f, "unsupported Provider lifecycle event: {event}")
            }
            Self::InvalidSignal(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for ProviderPayloadError {}
impl From<ProviderLifecycleInputError> for ProviderPayloadError {
    fn from(error: ProviderLifecycleInputError) -> Self {
        Self::InvalidSignal(error)
    }
}
/// provider が送った通知の本文を、domain の解釈に変える。
pub trait ProviderPayloadInterpreter: Send + Sync {
    /// 通知の本文 `payload` を解釈する。開始通知の解釈は
    /// [`ProviderPayloadInterpretation::session_start`] で、Stop の通知の解釈は
    /// [`ProviderPayloadInterpretation::stop`] で、活動を表す通知の解釈は
    /// [`ProviderPayloadInterpretation::activity`] で作る。サブエージェントの通知（`agent_id` を持つ通知）の
    /// 解釈は、通知の種類によらず、[`ProviderPayloadInterpretation::subagent`] で作る。
    ///
    /// 実装が読む通知は、次のとおりである。
    /// - Claude の Stop の通知の `background_tasks`。各要素の `type` を、背景の作業の種類
    ///   （`BackgroundTaskKind`）に変えて `stop` に渡す。`subagent` は `Subagent`、`workflow` は
    ///   `ProviderWorkflow`、ほかの値は `Other` である。
    /// - Claude のサブエージェントの通知。承認の要求（`PermissionRequest`）を `AwaitsPermission`、
    ///   tool の実行の前後（`PreToolUse`、`PostToolUse`）を `Progressed`、応答の終わり（`SubagentStop`）を
    ///   `Stopped` として `subagent` に渡す。
    /// - Codex のサブエージェントの開始の通知（`SubagentStart`）。通知の `transcript_path`
    ///   （そのサブエージェントの会話の記録）を持つ `Started` として `subagent` に渡す。`transcript_path` が
    ///   無い通知は、`Subagent` で返す。
    fn interpret(
        &self,
        provider: ProviderKind,
        binding_id: &str,
        scope: ProviderLifecycleScope,
        payload: &[u8],
    ) -> Result<ProviderPayloadInterpretation, ProviderPayloadError>;
}

#[cfg(test)]
#[path = "payload_test.rs"]
mod payload_tests;
