use super::super::ProviderLifecycleInputError;
use super::{ProviderKind, ProviderLifecycleScope};
use crate::domain::agent_session::AgentSessionActivity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderLifecycleSignal {
    binding_id: String,
    provider: ProviderKind,
    scope: ProviderLifecycleScope,
    kind: ProviderLifecycleSignalKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderLifecycleSignalKind {
    SessionStarted {
        provider_session_id: String,
        transcript_ref: Option<String>,
    },
    StopObserved {
        provider_session_id: String,
        transcript_ref: Option<String>,
    },
    StopFailed {
        provider_session_id: String,
        transcript_ref: Option<String>,
        reason: String,
    },
    ActivityObserved {
        provider_session_id: String,
        transcript_ref: Option<String>,
        activity: AgentSessionActivity,
    },
}

impl ProviderLifecycleSignal {
    /// 開始の signal を作る。開始の signal を作る入口は、ここだけである。
    ///
    /// `binding_id`、`provider_session_id`、`transcript_ref` のどれかが空のときは、`Empty` で失敗する。
    /// この確認は、次の確認より先に行う。
    ///
    /// provider が Codex で、会話の記録への参照 `transcript_ref` が無いときは、`MissingTranscript` で失敗する。
    /// Codex は、会話を保存しないスレッドの開始通知に参照を入れない。
    /// その通知の会話の ID を Session に関連付けると、Session は、自分の会話の開始通知と Stop を
    /// 受け付けなくなる。そのため、参照の無い Codex の開始の signal は作れない。
    pub fn session_started(
        binding_id: impl Into<String>,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        provider_session_id: impl Into<String>,
        transcript_ref: Option<&str>,
    ) -> Result<Self, ProviderLifecycleInputError> {
        let signal = Self::new(
            binding_id,
            provider,
            scope,
            ProviderLifecycleSignalKind::SessionStarted {
                provider_session_id: non_empty(provider_session_id.into(), "provider_session_id")?,
                transcript_ref: optional_non_empty(transcript_ref, "transcript_ref")?,
            },
        )?;
        if provider == ProviderKind::Codex && transcript_ref.is_none() {
            return Err(ProviderLifecycleInputError::MissingTranscript);
        }
        Ok(signal)
    }

    pub fn stop_observed(
        binding_id: impl Into<String>,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        provider_session_id: impl Into<String>,
        transcript_ref: Option<&str>,
    ) -> Result<Self, ProviderLifecycleInputError> {
        Self::new(
            binding_id,
            provider,
            scope,
            ProviderLifecycleSignalKind::StopObserved {
                provider_session_id: non_empty(provider_session_id.into(), "provider_session_id")?,
                transcript_ref: optional_non_empty(transcript_ref, "transcript_ref")?,
            },
        )
    }

    pub(crate) fn stop_failed(
        binding_id: impl Into<String>,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        provider_session_id: impl Into<String>,
        transcript_ref: Option<&str>,
        reason: impl Into<String>,
    ) -> Result<Self, ProviderLifecycleInputError> {
        Self::new(
            binding_id,
            provider,
            scope,
            ProviderLifecycleSignalKind::StopFailed {
                provider_session_id: non_empty(provider_session_id.into(), "provider_session_id")?,
                transcript_ref: optional_non_empty(transcript_ref, "transcript_ref")?,
                reason: non_empty(reason.into(), "reason")?,
            },
        )
    }

    pub fn activity_observed(
        binding_id: impl Into<String>,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        provider_session_id: impl Into<String>,
        transcript_ref: Option<&str>,
        activity: AgentSessionActivity,
    ) -> Result<Self, ProviderLifecycleInputError> {
        Self::new(
            binding_id,
            provider,
            scope,
            ProviderLifecycleSignalKind::ActivityObserved {
                provider_session_id: non_empty(provider_session_id.into(), "provider_session_id")?,
                transcript_ref: optional_non_empty(transcript_ref, "transcript_ref")?,
                activity,
            },
        )
    }

    fn new(
        binding_id: impl Into<String>,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        kind: ProviderLifecycleSignalKind,
    ) -> Result<Self, ProviderLifecycleInputError> {
        Ok(Self {
            binding_id: non_empty(binding_id.into(), "binding_id")?,
            provider,
            scope,
            kind,
        })
    }

    pub(crate) fn binding_id(&self) -> &str {
        &self.binding_id
    }

    pub(crate) fn provider(&self) -> ProviderKind {
        self.provider
    }

    pub(crate) fn scope(&self) -> &ProviderLifecycleScope {
        &self.scope
    }

    pub fn into_kind(self) -> ProviderLifecycleSignalKind {
        self.kind
    }
}

fn non_empty(value: String, field: &'static str) -> Result<String, ProviderLifecycleInputError> {
    if value.trim().is_empty() {
        Err(ProviderLifecycleInputError::Empty(field))
    } else {
        Ok(value)
    }
}

fn optional_non_empty(
    value: Option<&str>,
    field: &'static str,
) -> Result<Option<String>, ProviderLifecycleInputError> {
    value
        .map(|value| non_empty(value.to_string(), field))
        .transpose()
}

impl ProviderLifecycleSignal {
    pub fn is_session_started(&self) -> bool {
        matches!(
            self.kind,
            ProviderLifecycleSignalKind::SessionStarted { .. }
        )
    }
}

#[cfg(test)]
#[path = "provider_lifecycle_signal_test.rs"]
mod provider_lifecycle_signal_tests;
