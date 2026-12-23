use super::{
    ProviderKind, ProviderLifecycleInputError, ProviderLifecycleScope, ProviderLifecycleSignal,
};

/// provider の通知を、Session に反映するかで分けたもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderPayloadInterpretation {
    /// Session に反映する通知。
    Signal(ProviderLifecycleSignal),
    /// サブエージェントの通知。Session に反映しない。
    Subagent,
    /// 会話の記録への参照を持たない、Codex の開始通知。Session に反映しない。
    SessionStartWithoutTranscript,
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
    /// [`ProviderPayloadInterpretation::session_start`] で作る。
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
