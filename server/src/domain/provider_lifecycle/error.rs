#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderLifecycleInputError {
    Empty(&'static str),
    /// Codex の開始の signal に、会話の記録への参照が無い。
    MissingTranscript,
    /// サブエージェントの通知の `agent_id` が、サブエージェントの ID として使えない
    /// （`SubagentId::parse`）。空のとき、空白だけのとき、長さの上限を超えるときである。
    InvalidSubagentId,
}

impl std::fmt::Display for ProviderLifecycleInputError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty(field) => write!(formatter, "{field} must not be empty"),
            Self::MissingTranscript => {
                formatter.write_str("Codex session start requires transcript_ref")
            }
            Self::InvalidSubagentId => formatter.write_str("agent_id is not a valid subagent id"),
        }
    }
}

impl std::error::Error for ProviderLifecycleInputError {}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderLifecycleReplayError {
    EmptyHistory,
    FirstEventNotBindingArmed,
    DuplicateBindingArmed,
    BindingMismatch,
    InvalidTransition,
}

#[cfg(any(test, feature = "test-support"))]
impl std::fmt::Display for ProviderLifecycleReplayError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyHistory => formatter.write_str("provider lifecycle history is empty"),
            Self::FirstEventNotBindingArmed => {
                formatter.write_str("provider lifecycle history does not start with binding_armed")
            }
            Self::DuplicateBindingArmed => {
                formatter.write_str("provider lifecycle binding_armed is duplicated")
            }
            Self::BindingMismatch => {
                formatter.write_str("provider lifecycle event binding_id does not match")
            }
            Self::InvalidTransition => {
                formatter.write_str("provider lifecycle history contains an invalid transition")
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl std::error::Error for ProviderLifecycleReplayError {}
